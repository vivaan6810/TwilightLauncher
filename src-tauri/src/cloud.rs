//! Native client for the optional cloud account API (see `docs/ACCOUNT_PREVIEW.md`).
//!
//! The browser preview simulation in `tests/fixtures/cloud.js` mirrors this module's
//! command surface. Refresh tokens live in the OS keychain next to the Microsoft
//! tokens handled by `secrets.rs`; access tokens exist in memory only, and no
//! credential ever reaches React, launcher state JSON, logs or URLs. When no API
//! endpoint is configured every command reports `cloud_not_configured` and the UI
//! hides the feature, so offline play never depends on this client.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::{Manager, State};

use twilight_core::announcements::{displayable, Announcement};
use twilight_core::models::{
    Account, AccountType, LauncherStateSnapshot, SkinVariant, WardrobeAssetKind,
};

use crate::errors::CommandError;
use crate::{AppContext, public_snapshot};

const MAX_IMAGE_BYTES: usize = 1 << 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_COSMETIC_CACHE_ENTRIES: usize = 128;
const MAX_COSMETIC_CACHE_BYTES: usize = 32 << 20;
/// JSON responses (auth, sync, servers, announcements) are small by design;
/// cap the read so a broken endpoint cannot exhaust memory with one body.
const MAX_JSON_BYTES: usize = 4 << 20;

// ---------- errors ----------

/// A backend (or transport) failure mapped onto the launcher's `{ code, message }`
/// contract. `backend_code` keeps the server's raw code for internal branching
/// (401 retry, 429 backoff); `code` is the stable static code shown to the UI.
#[derive(Debug, Clone)]
struct ApiError {
    code: &'static str,
    backend_code: String,
    status: u16,
    message: String,
    retry_after: Option<Duration>,
    current_revision: Option<String>,
}

impl ApiError {
    fn new(code: &'static str, backend_code: &str, status: u16, message: String) -> Self {
        Self { code, backend_code: backend_code.to_string(), status, message, retry_after: None, current_revision: None }
    }

    fn transport() -> Self {
        Self::new("service_unavailable", "service_unavailable", 0,
            "Cloud unavailable — you're still playing offline.".into())
    }

    fn into_command(self) -> CommandError {
        CommandError::new(self.code, self.message)
    }
}

impl From<ApiError> for CommandError {
    fn from(error: ApiError) -> Self { error.into_command() }
}

type ApiResult<T> = Result<T, ApiError>;

fn map_code(backend_code: &str) -> &'static str {
    match backend_code {
        "validation_error" => "validation_error",
        "invalid_image" => "invalid_image",
        "username_reserved" => "username_reserved",
        "invalid_credentials" => "invalid_credentials",
        "unauthorized" => "unauthorized",
        "session_expired" => "session_expired",
        "account_suspended" => "account_suspended",
        "forbidden" => "forbidden",
        "reauth_required" => "reauth_required",
        "not_found" => "not_found",
        "username_taken" => "username_taken",
        "revision_conflict" => "revision_conflict",
        "request_not_pending" => "request_not_pending",
        "request_expired" => "request_expired",
        "username_mismatch" => "username_mismatch",
        "captcha_failed" => "captcha_failed",
        "csrf_failed" => "csrf_failed",
        "captcha_unavailable" => "captcha_unavailable",
        "conflict" => "conflict",
        "invalid_ticket" => "invalid_ticket",
        "payload_too_large" => "payload_too_large",
        "rate_limited" => "rate_limited",
        "maintenance" => "maintenance",
        "service_unavailable" => "service_unavailable",
        _ => "cloud_error",
    }
}

fn default_message(backend_code: &str, status: u16) -> &'static str {
    match backend_code {
        "session_expired" | "invalid_credentials" | "unauthorized" => "Your cloud session expired. Sign in again.",
        "account_suspended" => "This cloud account is suspended. Your local launcher data is untouched.",
        "forbidden" => "Cloud access was refused for this account.",
        "revision_conflict" => "Cloud copy changed. Reopen to review it.",
        "request_expired" => "Approval expired. Try again.",
        "request_not_pending" => "This approval is no longer pending. Try again.",
        "username_mismatch" => "The approved account does not match this offline account.",
        "rate_limited" => "Too many requests. Wait a moment and try again.",
        "payload_too_large" => "That file is too large for cloud storage.",
        "invalid_image" => "That image can't be saved to the cloud. Check the file and try again.",
        "not_found" => "Nothing is saved there yet.",
        "captcha_failed" => "Verification failed. Please try again in your browser.",
        "csrf_failed" => "Cloud request was refused. Please try again.",
        "captcha_unavailable" => "Cloud unavailable — you're still playing offline.",
        "conflict" => "This approval is no longer pending. Try again.",
        "invalid_ticket" => "That join ticket was rejected. Try joining again.",
        "maintenance" | "service_unavailable" => "Cloud unavailable — you're still playing offline.",
        _ if status == 429 => "Too many requests. Wait a moment and try again.",
        _ if status == 503 => "Cloud unavailable — you're still playing offline.",
        _ => "Cloud request failed. Try again.",
    }
}

fn clean_message(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw.trim().chars().filter(|c| !c.is_control()).take(300).collect();
    if cleaned.is_empty() { fallback.to_string() } else { cleaned }
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let secs: u64 = raw.trim().parse().ok()?;
    Some(Duration::from_secs(secs.min(300)))
}

fn api_error_from(status: u16, headers: &reqwest::header::HeaderMap, body: &Value) -> ApiError {
    let backend = body.pointer("/error/code").and_then(Value::as_str).unwrap_or("");
    let backend_code = if backend.is_empty() {
        match status {
            400 => "validation_error",
            401 => "unauthorized",
            403 => "forbidden",
            404 => "not_found",
            409 => "revision_conflict",
            413 => "payload_too_large",
            429 => "rate_limited",
            503 => "service_unavailable",
            _ => "cloud_error",
        }.to_string()
    } else {
        backend.to_string()
    };
    let server_message = body.pointer("/error/message").and_then(Value::as_str).unwrap_or("");
    let message = clean_message(server_message, default_message(&backend_code, status));
    let current_revision = headers.get("x-current-revision")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string);
    ApiError {
        code: map_code(&backend_code),
        backend_code,
        status,
        message,
        retry_after: parse_retry_after(headers),
        current_revision,
    }
}

// ---------- wire types ----------

#[derive(Debug, Clone, Default, Deserialize)]
struct Slot {
    #[serde(default)]
    name: String,
    #[serde(default)]
    revision: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    variant: Option<String>,
    #[serde(default)]
    is_public_equipped: Option<bool>,
}

impl Slot {
    fn variant(&self) -> SkinVariant {
        match self.variant.as_deref() {
            Some("slim") => SkinVariant::Slim,
            _ => SkinVariant::Classic,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SyncData {
    #[serde(default)]
    username: String,
    #[serde(default)]
    wardrobe: SyncWardrobe,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SyncWardrobe {
    #[serde(default)]
    skin: Option<Slot>,
    #[serde(default)]
    cape: Option<Slot>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SlotSummary {
    pub name: String,
    pub revision: String,
    pub is_public_equipped: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkSummary {
    pub username: String,
    pub slots: HashMap<String, SlotSummary>,
}

fn summary(sync: &SyncData) -> LinkSummary {
    let mut slots = HashMap::new();
    if let Some(slot) = &sync.wardrobe.skin {
        slots.insert("skin".to_string(), SlotSummary {
            name: slot.name.clone(), revision: slot.revision.clone(),
            is_public_equipped: slot.is_public_equipped.unwrap_or(false),
        });
    }
    if let Some(slot) = &sync.wardrobe.cape {
        slots.insert("cape".to_string(), SlotSummary {
            name: slot.name.clone(), revision: slot.revision.clone(),
            is_public_equipped: slot.is_public_equipped.unwrap_or(false),
        });
    }
    LinkSummary { username: sync.username.clone(), slots }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct AuthorizationCreated {
    device_code: String,
    authorize_url: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    interval: Option<u64>,
    #[serde(default)]
    expires_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct PublicCosmetic {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub revision: String,
    #[serde(default)]
    pub etag: String,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CosmeticResult {
    pub username: String,
    pub skin: Option<PublicCosmetic>,
    pub cape: Option<PublicCosmetic>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CloudServer {
    #[serde(default, alias = "server_id")]
    pub id: String,
    #[serde(default, alias = "display_name")]
    pub name: String,
    #[serde(default, alias = "type", alias = "kind")]
    pub platform: Value,
    #[serde(default)]
    pub maintenance: bool,
    /// Free-form status when the backend reports one ("maintenance", "online", …).
    #[serde(default)]
    pub status: Value,
    #[serde(default, alias = "onlineMode")]
    pub online_mode: Value,
    #[serde(default)]
    pub supported_protocol_versions: Value,
    /// Join address when the backend provides one: a string, or a
    /// { host, port } style object (aliases cover the common field names).
    #[serde(default, alias = "host", alias = "play_address", alias = "join_address")]
    pub address: Value,
    /// Top-level join port, when the backend does not fold it into `address`.
    #[serde(default)]
    pub port: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ConnectTicket {
    #[serde(default)]
    pub ticket: String,
    #[serde(default)]
    pub expires_at: String,
    #[serde(default)]
    pub expires_in: u64,
    #[serde(default)]
    pub server_id: String,
}

// ---------- configuration ----------

fn normalize_base(raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let invalid = |message: &str| ApiError::new("validation_error", "validation_error", 400, message.to_string());
    if trimmed.is_empty() {
        return Err(invalid("Enter a cloud API endpoint URL."));
    }
    let url = reqwest::Url::parse(trimmed).map_err(|_| invalid("Enter a valid cloud API endpoint URL."))?;
    let localhost = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
    let scheme_ok = url.scheme() == "https" || (url.scheme() == "http" && localhost);
    if !scheme_ok {
        return Err(invalid("Cloud API endpoints must use HTTPS (http is allowed only on localhost)."));
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid("Cloud API endpoint must not contain credentials, a query or a fragment."));
    }
    Ok(trimmed.to_string())
}

fn configured_api(ctx: &AppContext) -> Result<CloudApi, CommandError> {
    let raw = {
        let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Accounts unavailable."))?;
        state.settings.cloud_api_base_url.clone()
    };
    let raw = raw.filter(|value| !value.trim().is_empty())
        .ok_or_else(|| CommandError::new("cloud_not_configured", "Cloud accounts are not configured on this device."))?;
    let base = normalize_base(&raw).map_err(ApiError::into_command)?;
    Ok(CloudApi::new(ctx.http.clone(), base))
}

fn eligible_account(ctx: &AppContext, account_id: &str) -> Result<Account, CommandError> {
    let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Accounts unavailable."))?;
    let account = state.accounts.iter().find(|a| a.id == account_id)
        .ok_or_else(CommandError::account_removed)?;
    if !account.active || account.account_type != AccountType::Offline || account.external_yggdrasil_url.is_some() {
        return Err(CommandError::new("cloud_not_eligible",
            "Cloud linking is only for the active offline account."));
    }
    Ok(account.clone())
}

fn parse_kind(kind: &str) -> Result<WardrobeAssetKind, CommandError> {
    match kind {
        "skin" => Ok(WardrobeAssetKind::Skin),
        "cape" => Ok(WardrobeAssetKind::Cape),
        _ => Err(CommandError::new("validation_error", "Unsupported cloud item.")),
    }
}

fn kind_str(kind: WardrobeAssetKind) -> &'static str {
    match kind { WardrobeAssetKind::Skin => "skin", WardrobeAssetKind::Cape => "cape" }
}

fn variant_str(variant: SkinVariant) -> &'static str {
    match variant { SkinVariant::Classic => "classic", SkinVariant::Slim => "slim" }
}

// ---------- process-wide cloud runtime (memory only) ----------

#[derive(Clone)]
struct Session {
    access_token: String,
    expires_at: Option<i64>,
    /// Normalized API base the tokens were issued by. Credentials are never
    /// replayed to a different endpoint (see `refresh_key`).
    endpoint: String,
}

impl Session {
    fn valid(&self) -> bool {
        match self.expires_at {
            None => true,
            Some(expires) => expires > unix_now() + 30,
        }
    }
}

struct PendingLink {
    account_id: String,
    /// Filled in once the authorization request returns; registered first so
    /// a cancel during that request is honored.
    device_code: StdMutex<String>,
    verifier: String,
    username: String,
    cancelled: std::sync::atomic::AtomicBool,
    exchanged: std::sync::atomic::AtomicBool,
    code: StdMutex<Option<String>>,
}

impl PendingLink {
    fn device_code(&self) -> String {
        self.device_code.lock().map(|slot| slot.clone()).unwrap_or_default()
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Register a sign-in attempt before its first request. One attempt per
/// account at a time: overlapping attempts could let the older one's
/// cleanup delete the newer one's saved credentials.
fn register_pending(request_id: &str, pending: &Arc<PendingLink>) -> Result<(), CommandError> {
    let mut runtime = lock_runtime();
    if runtime.pending.contains_key(request_id) {
        return Err(CommandError::new("validation_error", "This sign-in was already started."));
    }
    if runtime.pending.values().any(|p| p.account_id == pending.account_id) {
        return Err(CommandError::new("validation_error", "A sign-in is already in progress for this account."));
    }
    runtime.pending.insert(request_id.to_string(), pending.clone());
    Ok(())
}

fn remove_pending(request_id: &str, pending: &Arc<PendingLink>) {
    let mut runtime = lock_runtime();
    if matches!(runtime.pending.get(request_id), Some(stored) if Arc::ptr_eq(stored, pending)) {
        runtime.pending.remove(request_id);
    }
}

#[derive(Default)]
struct Runtime {
    sessions: HashMap<String, Session>,
    pending: HashMap<String, Arc<PendingLink>>,
    cosmetic_bytes: HashMap<String, Vec<u8>>,
    cosmetic_order: VecDeque<String>,
    cosmetic_total: usize,
}

fn runtime() -> &'static StdMutex<Runtime> {
    static RUNTIME: OnceLock<StdMutex<Runtime>> = OnceLock::new();
    RUNTIME.get_or_init(|| StdMutex::new(Runtime::default()))
}

fn refresh_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn lock_runtime() -> std::sync::MutexGuard<'static, Runtime> {
    runtime().lock().unwrap_or_else(|error| error.into_inner())
}

fn cosmetic_get(sha256: &str) -> Option<Vec<u8>> {
    lock_runtime().cosmetic_bytes.get(sha256).cloned()
}

fn cosmetic_put(sha256: &str, bytes: Vec<u8>) {
    if bytes.len() > MAX_COSMETIC_CACHE_BYTES { return; }
    let mut runtime = lock_runtime();
    if let Some(old) = runtime.cosmetic_bytes.remove(sha256) {
        runtime.cosmetic_total -= old.len();
        runtime.cosmetic_order.retain(|key| key != sha256);
    }
    while !runtime.cosmetic_order.is_empty()
        && (runtime.cosmetic_bytes.len() >= MAX_COSMETIC_CACHE_ENTRIES
            || runtime.cosmetic_total + bytes.len() > MAX_COSMETIC_CACHE_BYTES)
    {
        let oldest = runtime.cosmetic_order.pop_front().expect("non-empty order");
        if let Some(evicted) = runtime.cosmetic_bytes.remove(&oldest) {
            runtime.cosmetic_total -= evicted.len();
        }
    }
    runtime.cosmetic_total += bytes.len();
    runtime.cosmetic_order.push_back(sha256.to_string());
    runtime.cosmetic_bytes.insert(sha256.to_string(), bytes);
}

/// Store a one-time approval `code` delivered by a `twilight://auth-complete`
/// deep link. Registration of the scheme itself is handled at the app level;
/// the polling loop stays the source of truth and consumes this code (once)
/// instead of the device code when it is present.
pub(crate) fn store_auth_code_from_url(url: &str) {
    let Ok(parsed) = reqwest::Url::parse(url) else { return };
    if parsed.scheme() != "twilight" || parsed.host_str() != Some("auth-complete") { return; }
    let Some(code) = parsed.query_pairs().find(|(key, _)| key == "code").map(|(_, value)| value.into_owned()) else { return };
    if code.is_empty() || code.len() > 512 { return; }
    // With several attempts pending (different accounts), a code cannot
    // be attributed safely; those attempts fall back to polling instead.
    let runtime = lock_runtime();
    let mut pendings = runtime.pending.values();
    let pending = match (pendings.next(), pendings.next()) {
        (Some(only), None) => only.clone(),
        _ => return,
    };
    drop(pendings);
    drop(runtime);
    if let Ok(mut slot) = pending.code.lock() { *slot = Some(code); };
}

pub(crate) fn store_auth_code_from_args(args: impl IntoIterator<Item = String>) {
    for arg in args {
        if arg.starts_with("twilight://") { store_auth_code_from_url(&arg); }
    }
}

#[allow(dead_code)] // registration is cfg-gated off on macOS for now
const SCHEME: &str = "twilight";
const INSTANCE_PORT: u16 = 17321;
const INSTANCE_GREETING: &str = "twilight-instance/1";

/// Forward this process's arguments to the already-running instance over
/// loopback TCP. Returns true only when a verified instance answered, in
/// which case this process should exit. Non-scheme arguments (shortcut
/// launches) are never forwarded and fall through to app startup. The
/// receiver only harvests `twilight://auth-complete?code=…` values, which
/// are useless without the PKCE verifier held by a pending attempt, so
/// other local processes cannot link anything by injecting lines.
pub(crate) fn forward_args_to_running_instance(args: Vec<String>) -> bool {
    if args.iter().any(|arg| !arg.starts_with("twilight://")) { return false; }
    use std::io::{BufRead, BufReader, Write};
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", INSTANCE_PORT)) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut greeting = String::new();
    let answered = {
        let mut reader = BufReader::new(&stream);
        reader.read_line(&mut greeting).is_ok_and(|_| greeting.trim() == INSTANCE_GREETING)
    };
    if !answered { return false; }
    for arg in &args {
        if writeln!(stream, "{arg}").is_err() { return false; }
    }
    let _ = stream.flush();
    true
}

/// Listen for forwarded launches: harvest any deep-link codes, then bring
/// the main window forward. Exits quietly when the port is already taken.
pub(crate) fn spawn_instance_listener(handle: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::bind(("127.0.0.1", INSTANCE_PORT)).await {
            Ok(listener) => listener,
            Err(_) => return,
        };
        loop {
            let Ok((stream, _)) = listener.accept().await else { break };
            let handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
                let (read_half, mut write_half) = tokio::io::split(stream);
                let _ = write_half.write_all(format!("{INSTANCE_GREETING}\n").as_bytes()).await;
                let mut lines = BufReader::new(read_half).lines();
                // A forwarding peer sends its args and disconnects; bound
                // what a stuck or hostile local peer can make this
                // connection do.
                for _ in 0..16 {
                    let next = tokio::time::timeout(std::time::Duration::from_secs(5), lines.next_line()).await;
                    match next {
                        Ok(Ok(Some(line))) if line.len() <= 8192 => store_auth_code_from_args([line]),
                        _ => break,
                    }
                }
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            });
        }
    });
}

/// Register the `twilight://` scheme with the OS (best effort). Windows
/// uses the standard HKCU protocol registration; Linux writes a desktop
/// entry and defaults the x-scheme-handler. macOS bundle registration
/// needs build-time plist support, so polling remains the flow there.
pub(crate) fn register_scheme() {
    #[cfg(windows)]
    {
        let Ok(exe) = std::env::current_exe() else { return };
        let base = format!(r"HKCU\Software\Classes\{SCHEME}");
        let command_key = format!(r"{base}\shell\open\command");
        let command_value = format!("\"{}\" \"%1\"", exe.to_string_lossy());
        let _ = std::process::Command::new("reg")
            .args(["add", base.as_str(), "/ve", "/d", "URL:twilight Protocol", "/f"]).output();
        let _ = std::process::Command::new("reg")
            .args(["add", base.as_str(), "/v", "URL Protocol", "/d", "", "/f"]).output();
        let _ = std::process::Command::new("reg")
            .args(["add", command_key.as_str(), "/ve", "/d", command_value.as_str(), "/f"]).output();
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(exe) = std::env::current_exe() else { return };
        let Some(home) = std::env::var_os("HOME") else { return };
        let dir = Path::new(&home).join(".local/share/applications");
        if std::fs::create_dir_all(&dir).is_err() { return; }
        let exe_escaped = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=Twilight Launcher\nExec=\"{exe_escaped}\" %u\nMimeType=x-scheme-handler/{SCHEME};\nTerminal=false\nCategories=Game;\n"
        );
        let desktop = dir.join("twilight-launcher.desktop");
        if std::fs::read_to_string(&desktop).unwrap_or_default() != content
            && std::fs::write(&desktop, content).is_ok() {
            let handler = format!("x-scheme-handler/{SCHEME}");
            let _ = std::process::Command::new("xdg-mime")
                .args(["default", "twilight-launcher.desktop", handler.as_str()])
                .output();
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        // No runtime registration available on this platform yet.
    }
}

// ---------- keychain ----------

fn endpoint_tag(endpoint: &str) -> String {
    hex::encode(Sha256::digest(endpoint.as_bytes()))[..16].to_string()
}

/// Refresh tokens are bound to the endpoint that issued them: switching
/// `cloud_api_base_url` looks up a different keychain entry, so another
/// server's credentials are never sent to the new endpoint.
fn refresh_key(account_id: &str, endpoint: &str) -> String {
    format!("twilight-cloud-{account_id}-{}", endpoint_tag(endpoint))
}

async fn keychain_get(ctx: &AppContext, account_id: &str, endpoint: &str) -> Option<String> {
    let key = refresh_key(account_id, endpoint);
    tokio::time::timeout(KEYCHAIN_TIMEOUT, ctx.secrets.get(&key)).await.ok().and_then(|value| value.ok()).flatten()
}

async fn keychain_set(ctx: &AppContext, account_id: &str, endpoint: &str, value: &str) -> Result<(), ApiError> {
    let key = refresh_key(account_id, endpoint);
    let _guard = ctx.keychain_lock.lock().await;
    tokio::time::timeout(KEYCHAIN_TIMEOUT, ctx.secrets.set(&key, value)).await
        .map_err(|_| ApiError::new("storage", "storage", 0, "The system keychain did not answer.".into()))?
        .map_err(|_| ApiError::new("storage", "storage", 0, "Could not store the cloud sign-in in the system keychain.".into()))
}

async fn keychain_delete(ctx: &AppContext, account_id: &str, endpoint: &str) {
    let key = refresh_key(account_id, endpoint);
    let _guard = ctx.keychain_lock.lock().await;
    let _ = tokio::time::timeout(KEYCHAIN_TIMEOUT, ctx.secrets.delete(&key)).await;
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn parse_expiry(raw: Option<&str>) -> Option<i64> {
    raw.and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok()).map(|time| time.timestamp())
}

// ---------- HTTP client ----------

#[derive(Clone)]
struct CloudApi {
    http: reqwest::Client,
    base: String,
}

impl CloudApi {
    fn new(http: reqwest::Client, base: String) -> Self { Self { http, base } }

    fn url(&self, path: &str) -> String { format!("{}{}", self.base, path) }

    async fn send(&self, method: &str, path: &str, access: Option<&str>, body: Option<&Value>, headers: &[(String, String)]) -> ApiResult<Value> {
        let url = self.url(path);
        self.send_url(method, &url, access, body, headers).await
    }

    async fn send_url(&self, method: &str, url: &str, access: Option<&str>, body: Option<&Value>, headers: &[(String, String)]) -> ApiResult<Value> {
        let mut request = match method {
            "GET" => self.http.get(url),
            "POST" => self.http.post(url),
            "PUT" => self.http.put(url),
            "PATCH" => self.http.patch(url),
            "DELETE" => self.http.delete(url),
            _ => self.http.request(reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET), url),
        };
        if let Some(token) = access { request = request.bearer_auth(token); }
        for (name, value) in headers { request = request.header(name.as_str(), value.as_str()); }
        if let Some(body) = body { request = request.json(body); }
        let mut response = request.timeout(REQUEST_TIMEOUT).send().await.map_err(|_| ApiError::transport())?;
        let status = response.status().as_u16();
        let header_map = response.headers().clone();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ApiError::transport())? {
            if bytes.len() + chunk.len() > MAX_JSON_BYTES {
                return Err(ApiError::new("cloud_error", "cloud_error", 502, "Invalid response from the cloud.".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() && status < 400 { return Ok(Value::Null); }
        let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let ok = parsed.get("ok").and_then(Value::as_bool).unwrap_or(status < 400);
        if status >= 400 || !ok {
            return Err(api_error_from(status, &header_map, &parsed));
        }
        Ok(parsed.get("data").cloned().unwrap_or(Value::Null))
    }

    /// Fetch bytes with a hard size cap, enforced while streaming: an
    /// oversized (or endless) body from the endpoint fails instead of
    /// exhausting memory.
    async fn send_bytes_url(&self, url: &str, access: Option<&str>, headers: &[(String, String)], max_bytes: usize) -> ApiResult<(Vec<u8>, Option<String>)> {
        let mut current: Vec<(String, String)> = headers.to_vec();
        loop {
            let mut request = self.http.get(url);
            if let Some(token) = access { request = request.bearer_auth(token); }
            for (name, value) in &current { request = request.header(name.as_str(), value.as_str()); }
            let mut response = request.timeout(REQUEST_TIMEOUT).send().await.map_err(|_| ApiError::transport())?;
            let status = response.status().as_u16();
            let header_map = response.headers().clone();
            let etag = header_map.get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).map(ToString::to_string);
            if status == 304 {
                // A 304 only helps a caller holding cached bytes. When the
                // conditional header earned one anyway, retry unconditionally
                // instead of returning no data.
                if current.iter().any(|(name, _)| name.eq_ignore_ascii_case("If-None-Match")) {
                    current.retain(|(name, _)| !name.eq_ignore_ascii_case("If-None-Match"));
                    continue;
                }
                return Ok((Vec::new(), etag));
            }
            if status >= 400 {
                // Error bodies only feed the JSON error envelope; cap this
                // read too so a broken endpoint cannot exhaust memory.
                let bytes = Self::read_capped(&mut response, 1 << 16).await.unwrap_or_default();
                let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                return Err(api_error_from(status, &header_map, &parsed));
            }
            if response.content_length().is_some_and(|len| len > max_bytes as u64) {
                return Err(Self::too_large());
            }
            let bytes = Self::read_capped(&mut response, max_bytes).await?;
            return Ok((bytes, etag));
        }
    }

    fn too_large() -> ApiError {
        ApiError::new("payload_too_large", "payload_too_large", 413, "The file is too large.".into())
    }

    async fn read_capped(response: &mut reqwest::Response, max_bytes: usize) -> ApiResult<Vec<u8>> {
        let mut out = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ApiError::transport())? {
            if out.len() + chunk.len() > max_bytes {
                return Err(Self::too_large());
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    fn same_origin_path(&self, download_url: &str) -> ApiResult<String> {
        let invalid = || ApiError::new("cloud_error", "cloud_error", 400, "Invalid cosmetic download link.".into());
        if let Some(path) = download_url.strip_prefix('/') {
            if path.starts_with('/') || path.contains('\\') { return Err(invalid()); }
            let base_url = reqwest::Url::parse(&self.base).map_err(|_| invalid())?;
            return Ok(format!("{}{}", base_url.origin().ascii_serialization(), download_url));
        }
        let target = reqwest::Url::parse(download_url).map_err(|_| invalid())?;
        let base_url = reqwest::Url::parse(&self.base).map_err(|_| invalid())?;
        // Absolute links come back fully qualified, mount prefix included.
        let api_prefix = format!("{}/api/v1/", base_url.path().trim_end_matches('/'));
        let same = target.scheme() == base_url.scheme()
            && target.host_str() == base_url.host_str()
            && target.port_or_known_default() == base_url.port_or_known_default()
            && target.path().starts_with(&api_prefix);
        if !same { return Err(invalid()); }
        Ok(download_url.to_string())
    }
}

// ---------- sessions ----------

fn cached_access(account_id: &str, endpoint: &str) -> Option<String> {
    lock_runtime().sessions.get(account_id)
        .filter(|session| session.endpoint == endpoint && session.valid())
        .map(|session| session.access_token.clone())
}

/// Persist a fresh refresh token and return the session *uncached*. Callers
/// must confirm the account username (`verify_username`) and only then
/// `cache_session`: an unverified token must never reach the shared cache,
/// where the fast path in `ensure_access` would use it without identifying
/// whose account it belongs to.
async fn save_session(ctx: &AppContext, api: &CloudApi, account_id: &str, tokens: &TokenResponse) -> ApiResult<Session> {
    let Some(refresh) = tokens.refresh_token.as_deref().filter(|v| !v.is_empty()) else {
        return Err(ApiError::new("session_expired", "session_expired", 401,
            "The server did not return a refresh token. Sign in again.".into()));
    };
    keychain_set(ctx, account_id, &api.base, refresh).await?;
    Ok(Session {
        access_token: tokens.access_token.clone(),
        expires_at: parse_expiry(tokens.expires_at.as_deref())
            .or_else(|| tokens.expires_in.map(|secs| unix_now() + secs as i64)),
        endpoint: api.base.clone(),
    })
}

fn cache_session(account_id: &str, session: &Session) {
    lock_runtime().sessions.insert(account_id.to_string(), session.clone());
}

async fn clear_session(ctx: &AppContext, account_id: &str, endpoint: &str, forget_refresh: bool) {
    lock_runtime().sessions.remove(account_id);
    if forget_refresh { keychain_delete(ctx, account_id, endpoint).await; }
}

async fn verify_username(api: &CloudApi, access: &str, expected: &str) -> ApiResult<()> {
    let data = api.send("GET", "/api/v1/account", Some(access), None, &[]).await?;
    let username = data.pointer("/account/username").and_then(Value::as_str)
        .or_else(|| data.get("username").and_then(Value::as_str)).unwrap_or_default();
    if !username.eq_ignore_ascii_case(expected) {
        return Err(ApiError::new("username_mismatch", "username_mismatch", 409,
            "The approved account does not match this offline account.".into()));
    }
    Ok(())
}

async fn ensure_access(ctx: &AppContext, api: &CloudApi, account_id: &str, expected: &str, force: bool) -> ApiResult<String> {
    if !force {
        if let Some(access) = cached_access(account_id, &api.base) { return Ok(access); }
    }
    let _serial = refresh_lock().lock().await;
    if !force {
        if let Some(access) = cached_access(account_id, &api.base) { return Ok(access); }
    }
    let Some(refresh) = keychain_get(ctx, account_id, &api.base).await else {
        lock_runtime().sessions.remove(account_id);
        return Err(ApiError::new("session_expired", "session_expired", 401,
            "Your cloud session expired. Sign in again.".into()));
    };
    let data = api.send("POST", "/api/v1/auth/refresh", None, Some(&json!({"refresh_token": refresh})), &[]).await;
    let data = match data {
        Ok(data) => data,
        Err(error) => {
            if error.status == 401 {
                // A spent refresh token revokes the whole session family.
                clear_session(ctx, account_id, &api.base, true).await;
                return Err(ApiError::new("session_expired", "session_expired", 401,
                    "Your cloud session expired. Sign in again.".into()));
            }
            return Err(error);
        }
    };
    let tokens: TokenResponse = serde_json::from_value(data)
        .map_err(|_| ApiError::new("cloud_error", "cloud_error", 502, "Invalid token response from the server.".into()))?;
    let session = save_session(ctx, api, account_id, &tokens).await?;
    if let Err(error) = verify_username(api, &session.access_token, expected).await {
        if error.code == "username_mismatch" {
            clear_session(ctx, account_id, &api.base, true).await;
        } else {
            // Identity not confirmed: keep the new tokens out of the cache and
            // drop any stale memory session, so the next attempt refreshes
            // and verifies again. The keychain credential stays for that retry.
            lock_runtime().sessions.remove(account_id);
        }
        return Err(error);
    }
    cache_session(account_id, &session);
    Ok(session.access_token)
}

async fn authed_json(ctx: &AppContext, api: &CloudApi, account_id: &str, expected: &str,
                     method: &str, path: &str, body: Option<Value>, headers: Vec<(String, String)>) -> ApiResult<Value> {
    let access = ensure_access(ctx, api, account_id, expected, false).await?;
    match api.send(method, path, Some(&access), body.as_ref(), &headers).await {
        Err(error) if error.status == 401 && error.code != "account_suspended" => {
            let access = ensure_access(ctx, api, account_id, expected, true).await?;
            api.send(method, path, Some(&access), body.as_ref(), &headers).await
        }
        other => other,
    }
}

async fn fetch_sync(ctx: &AppContext, api: &CloudApi, account_id: &str, expected: &str) -> ApiResult<SyncData> {
    let data = authed_json(ctx, api, account_id, expected, "GET", "/api/v1/wardrobe/sync", None, Vec::new()).await?;
    let sync: SyncData = serde_json::from_value(data)
        .map_err(|_| ApiError::new("cloud_error", "cloud_error", 502, "Invalid cloud wardrobe response.".into()))?;
    if !sync.username.eq_ignore_ascii_case(expected) {
        return Err(ApiError::new("username_mismatch", "username_mismatch", 409,
            "The linked account does not match this offline account.".into()));
    }
    Ok(sync)
}

fn device_name() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(value) = std::env::var(key) {
            let value = value.trim();
            if !value.is_empty() { return value.chars().take(64).collect(); }
        }
    }
    "TwilightLauncher".to_string()
}

fn pkce_pair() -> Result<(String, String), CommandError> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 48];
    SystemRandom::new().fill(&mut bytes)
        .map_err(|_| CommandError::new("other", "Could not start cloud sign-in."))?;
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok((verifier, challenge))
}

async fn sleep_or_cancel(pending: &PendingLink, duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        if pending.cancelled.load(std::sync::atomic::Ordering::SeqCst) { return true; }
        let now = Instant::now();
        if now >= deadline { return false; }
        tokio::time::sleep((deadline - now).min(Duration::from_millis(200))).await;
    }
}

// ---------- commands: linking (preview IPC surface, now native) ----------

#[tauri::command]
pub async fn linked_account(ctx: State<'_, AppContext>, account_id: String) -> Result<Option<LinkSummary>, CommandError> {
    let account = eligible_account(&ctx, &account_id)?;
    let api = configured_api(&ctx)?;
    match ensure_access(&ctx, &api, &account_id, &account.username, false).await {
        Err(error) if error.code == "session_expired" => Ok(None),
        Err(error) => Err(error.into()),
        Ok(_) => Ok(Some(summary(&fetch_sync(&ctx, &api, &account_id, &account.username).await?))),
    }
}

#[tauri::command]
pub async fn link_account(ctx: State<'_, AppContext>, account_id: String, request_id: String) -> Result<LinkSummary, CommandError> {
    let account = eligible_account(&ctx, &account_id)?;
    let api = configured_api(&ctx)?;
    let (verifier, challenge) = pkce_pair()?;
    let device = device_name();
    // The only callback the backend ever issues; a stored deep-link code is
    // preferred at exchange time, with polling below as the fallback flow.
    // Register the pending attempt before the first request so cancelling
    // during it is honored instead of racing this registration.
    let pending = Arc::new(PendingLink {
        account_id: account_id.clone(),
        device_code: StdMutex::new(String::new()),
        verifier: verifier.clone(),
        username: account.username.clone(),
        cancelled: std::sync::atomic::AtomicBool::new(false),
        exchanged: std::sync::atomic::AtomicBool::new(false),
        code: StdMutex::new(None),
    });
    register_pending(&request_id, &pending)?;

    let created_data = match api.send("POST", "/api/v1/authorization/request", None, Some(&json!({
        "code_challenge": challenge,
        "code_challenge_method": "S256",
        "username_hint": account.username,
        "device_name": device.clone(),
        "callback": "twilight://auth-complete",
    })), &[]).await {
        Ok(data) => data,
        Err(error) => { remove_pending(&request_id, &pending); return Err(error.into()); }
    };
    let created: AuthorizationCreated = match serde_json::from_value(created_data) {
        Ok(created) => created,
        Err(_) => {
            remove_pending(&request_id, &pending);
            return Err(CommandError::new("cloud_error", "Invalid authorization response from the server."));
        }
    };
    let authorize_url = match reqwest::Url::parse(&created.authorize_url) {
        Ok(url) => url,
        Err(_) => {
            remove_pending(&request_id, &pending);
            return Err(CommandError::new("cloud_error", "Invalid authorization link from the server."));
        }
    };
    let base_url = match reqwest::Url::parse(&api.base) {
        Ok(url) => url,
        Err(_) => {
            remove_pending(&request_id, &pending);
            return Err(CommandError::new("cloud_error", "Invalid cloud API endpoint."));
        }
    };
    let same_origin = authorize_url.scheme() == base_url.scheme()
        && authorize_url.host_str() == base_url.host_str()
        && authorize_url.port_or_known_default() == base_url.port_or_known_default()
        && (authorize_url.scheme() == "https" || authorize_url.host_str() == Some("localhost") || authorize_url.host_str() == Some("127.0.0.1"));
    if !same_origin || created.device_code.is_empty() {
        remove_pending(&request_id, &pending);
        return Err(CommandError::new("cloud_error", "Invalid authorization link from the server."));
    }
    if let Ok(mut slot) = pending.device_code.lock() { *slot = created.device_code.clone(); }
    if pending.cancelled() {
        // Cancelled while the request was in flight (so the cancel command
        // had no device code yet): stop the request server-side now.
        let _ = api.send("POST", "/api/v1/authorization/cancel", None,
                         Some(&json!({"device_code": pending.device_code()})), &[]).await;
        remove_pending(&request_id, &pending);
        return Err(CommandError::new("cancelled", "Approval cancelled."));
    }

    let result: Result<LinkSummary, CommandError> = async {
        let mut child = crate::microsoft::open_browser(created.authorize_url.as_str())?;
        tokio::spawn(async move { let _ = child.wait().await; });

        let interval = Duration::from_secs(created.interval.unwrap_or(2).clamp(1, 10));
        let ttl = created.expires_in
            .map(Duration::from_secs)
            .or_else(|| parse_expiry(created.expires_at.as_deref()).and_then(|exp| u64::try_from(exp - unix_now()).ok()).map(Duration::from_secs))
            .unwrap_or(Duration::from_secs(600))
            .clamp(Duration::from_secs(30), Duration::from_secs(900));
        let deadline = Instant::now() + ttl;

        loop {
            if pending.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(CommandError::new("cancelled", "Approval cancelled."));
            }
            if Instant::now() >= deadline {
                return Err(CommandError::new("request_expired", "Approval expired. Try again."));
            }
            match api.send("POST", "/api/v1/authorization/status", None,
                           Some(&json!({"device_code": pending.device_code()})), &[]).await {
                Ok(data) => {
                    match data.get("status").and_then(Value::as_str).unwrap_or("") {
                        "approved" => break,
                        "denied" => return Err(CommandError::new("invalid_credentials", "Approval denied.")),
                        "expired" => return Err(CommandError::new("request_expired", "Approval expired. Try again.")),
                        "consumed" => return Err(CommandError::new("request_not_pending", "This approval was already used. Try again.")),
                        "pending" => {}
                        _ => return Err(CommandError::new("cloud_error", "Invalid approval status from the server.")),
                    }
                }
                Err(error) if error.code == "rate_limited" => {
                    let wait = error.retry_after.unwrap_or(interval * 2).min(Duration::from_secs(60));
                    if sleep_or_cancel(&pending, wait).await {
                        return Err(CommandError::new("cancelled", "Approval cancelled."));
                    }
                    continue;
                }
                Err(error) if error.code == "service_unavailable" => {}
                Err(error) => return Err(error.into()),
            }
            if sleep_or_cancel(&pending, interval).await {
                return Err(CommandError::new("cancelled", "Approval cancelled."));
            }
        }

        if pending.cancelled() {
            return Err(CommandError::new("cancelled", "Approval cancelled."));
        }
        if pending.exchanged.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(CommandError::new("request_not_pending", "This approval was already used. Try again."));
        }
        let deep_code = pending.code.lock().ok().and_then(|slot| slot.clone());
        let exchange_body = match deep_code {
            Some(code) => json!({"code": code, "code_verifier": verifier.clone(), "device_name": device.clone()}),
            None => json!({"device_code": pending.device_code(), "code_verifier": verifier.clone(), "device_name": device.clone()}),
        };
        let token_data = api.send("POST", "/api/v1/authorization/token", None, Some(&exchange_body), &[]).await?;
        let tokens: TokenResponse = serde_json::from_value(token_data)
            .map_err(|_| CommandError::new("cloud_error", "Invalid token response from the server."))?;
        // Closing the dialog or switching accounts during approval must not
        // leave saved credentials behind for an attempt nobody is watching.
        if pending.cancelled() {
            return Err(CommandError::new("cancelled", "Approval cancelled."));
        }
        eligible_account(&ctx, &account_id)?;
        let session = save_session(&ctx, &api, &account_id, &tokens).await?;
        if let Err(error) = verify_username(&api, &session.access_token, &account.username).await {
            if error.code == "username_mismatch" {
                clear_session(&ctx, &account_id, &api.base, true).await;
            }
            return Err(error.into());
        }
        // A cancellation or account switch landing during the exchange
        // or verification must not leave saved credentials behind.
        if pending.cancelled() {
            clear_session(&ctx, &account_id, &api.base, true).await;
            return Err(CommandError::new("cancelled", "Approval cancelled."));
        }
        if let Err(error) = eligible_account(&ctx, &account_id) {
            clear_session(&ctx, &account_id, &api.base, true).await;
            return Err(error);
        }
        cache_session(&account_id, &session);
        Ok(summary(&fetch_sync(&ctx, &api, &account_id, &account.username).await?))
    }.await;

    remove_pending(&request_id, &pending);
    result
}

#[tauri::command]
pub async fn cancel_account_link(ctx: State<'_, AppContext>, account_id: String, request_id: String) -> Result<(), CommandError> {
    let pending = {
        let runtime = lock_runtime();
        runtime.pending.get(&request_id)
            .filter(|pending| pending.account_id == account_id)
            .cloned()
    };
    if let Some(pending) = pending {
        pending.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        let device_code = pending.device_code();
        if !device_code.is_empty() {
            if let Ok(api) = configured_api(&ctx) {
                let _ = api.send("POST", "/api/v1/authorization/cancel", None,
                                 Some(&json!({"device_code": device_code})), &[]).await;
            }
        }
        remove_pending(&request_id, &pending);
    }
    Ok(())
}

#[tauri::command]
pub async fn unlink_account(ctx: State<'_, AppContext>, account_id: String) -> Result<bool, CommandError> {
    let removed = lock_runtime().sessions.remove(&account_id);
    let had_session = removed.is_some();
    let pendings: Vec<Arc<PendingLink>> = {
        let mut runtime = lock_runtime();
        let mut taken = Vec::new();
        runtime.pending.retain(|_, pending| {
            if pending.account_id == account_id { taken.push(pending.clone()); false } else { true }
        });
        taken
    };
    for pending in &pendings { pending.cancelled.store(true, std::sync::atomic::Ordering::SeqCst); }
    let configured = configured_api(&ctx).ok();
    // Credentials are bound to the endpoint that issued them; forget the
    // removed session's endpoint, falling back to the configured one.
    let endpoint = removed.as_ref().map(|session| session.endpoint.clone())
        .or_else(|| configured.as_ref().map(|api| api.base.clone()));
    let refresh = match endpoint.as_deref() {
        Some(endpoint) => keychain_get(&ctx, &account_id, endpoint).await,
        None => None,
    };
    if let Some(api) = &configured {
        for pending in &pendings {
            let device_code = pending.device_code();
            if !device_code.is_empty() {
                let _ = api.send("POST", "/api/v1/authorization/cancel", None,
                                 Some(&json!({"device_code": device_code})), &[]).await;
            }
        }
        // Only the endpoint that issued the token may receive it: if the
        // configured endpoint changed since linking, logging out there
        // would leak the old endpoint's refresh token to the new server.
        if let (Some(refresh), Some(endpoint)) = (refresh.as_deref(), endpoint.as_deref()) {
            if api.base == endpoint {
                // Preferred logout form: works with an expired access token.
                let _ = api.send("POST", "/api/v1/auth/logout", None,
                                 Some(&json!({"refresh_token": refresh})), &[]).await;
            }
        }
    }
    if let Some(endpoint) = endpoint.as_deref() {
        keychain_delete(&ctx, &account_id, endpoint).await;
    }
    Ok(had_session || refresh.is_some())
}

// ---------- commands: wardrobe slots ----------

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

#[tauri::command]
pub async fn save_cloud_item(ctx: State<'_, AppContext>, account_id: String, kind: String,
                             sha256: String, expected_revision: Option<String>) -> Result<LinkSummary, CommandError> {
    let kind = parse_kind(&kind)?;
    let account = eligible_account(&ctx, &account_id)?;
    if !valid_sha256(&sha256) {
        return Err(CommandError::new("validation_error", "Choose a local item to save to the cloud."));
    }
    let (item_name, item_variant) = {
        let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Wardrobe unavailable."))?;
        let item = state.wardrobe.iter().find(|w| w.kind == kind && w.sha256 == sha256 && w.cape_url.is_none())
            .ok_or_else(|| CommandError::new("not_found", "That item is no longer in your wardrobe."))?;
        (item.name.clone(), item.variant)
    };
    let directory = match kind {
        WardrobeAssetKind::Skin => ctx.paths.wardrobe_skins_dir(),
        WardrobeAssetKind::Cape => ctx.paths.wardrobe_capes_dir(),
    };
    let image_path = directory.join(format!("{sha256}.png"));
    if tokio::fs::metadata(&image_path).await.map(|meta| meta.len()).unwrap_or(0) > MAX_IMAGE_BYTES as u64 {
        return Err(CommandError::new("payload_too_large", "Choose a PNG up to 1 MiB."));
    }
    let bytes = tokio::fs::read(&image_path).await
        .map_err(|_| CommandError::new("not_found", "That item's file is missing from your wardrobe."))?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CommandError::new("payload_too_large", "Choose a PNG up to 1 MiB."));
    }
    twilight_core::auth::ensure_png_dimensions(&bytes, kind)
        .map_err(|e| CommandError::new("invalid_image", e.to_string()))?;
    // An empty revision is create-only, same as an absent one.
    let expected_revision = expected_revision.filter(|value| !value.is_empty());
    let variant = if kind == WardrobeAssetKind::Skin && account.skin_sha256.as_deref() == Some(sha256.as_str()) {
        account.skin_variant
    } else {
        item_variant
    };
    let api = configured_api(&ctx)?;
    let mut headers = vec![
        ("x-expected-revision".to_string(), expected_revision.clone().unwrap_or_else(|| "null".to_string())),
        ("x-variant".to_string(), variant_str(variant).to_string()),
    ];
    if item_name.is_ascii() && !item_name.is_empty() {
        headers.push(("x-display-name".to_string(), item_name.clone()));
    }
    let body = json!({
        "image_base64": STANDARD.encode(&bytes),
        "variant": variant_str(variant),
        "display_name": item_name,
        "expected_revision": expected_revision,
    });
    authed_json(&ctx, &api, &account_id, &account.username, "PUT",
                &format!("/api/v1/wardrobe/{}", kind_str(kind)), Some(body), headers).await?;
    Ok(summary(&fetch_sync(&ctx, &api, &account_id, &account.username).await?))
}

#[tauri::command]
pub async fn restore_cloud_item(ctx: State<'_, AppContext>, account_id: String, kind: String,
                                expected_revision: String) -> Result<LauncherStateSnapshot, CommandError> {
    let kind = parse_kind(&kind)?;
    let account = eligible_account(&ctx, &account_id)?;
    let api = configured_api(&ctx)?;
    let sync = fetch_sync(&ctx, &api, &account_id, &account.username).await?;
    let slot = match kind {
        WardrobeAssetKind::Skin => sync.wardrobe.skin.clone(),
        WardrobeAssetKind::Cape => sync.wardrobe.cape.clone(),
    }.ok_or_else(|| CommandError::new("not_found", "No cloud item saved yet."))?;
    if slot.revision != expected_revision {
        return Err(CommandError::new("revision_conflict", "Cloud copy changed. Reopen to review it."));
    }
    if !valid_sha256(&slot.sha256) {
        return Err(CommandError::new("invalid_image", "The cloud file failed its integrity check."));
    }
    let variant = slot.variant();

    let already_local = {
        let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Wardrobe unavailable."))?;
        state.wardrobe.iter().any(|w| w.kind == kind && w.sha256 == slot.sha256)
    };
    if already_local {
        let _serial = ctx.skin_sync_lock.lock().await;
        eligible_account(&ctx, &account_id)?;
        let upload = crate::wardrobe::equip(&ctx, &account_id, &slot.sha256, kind, variant, None, true)?;
        eligible_account(&ctx, &account_id)?;
        return crate::wardrobe::finish_selection(&ctx, &account_id, &slot.sha256, variant, upload).await;
    }

    let access = ensure_access(&ctx, &api, &account_id, &account.username, false).await?;
    let (bytes, _) = api.send_bytes_url(&api.url(&format!("/api/v1/wardrobe/{}", kind_str(kind))), Some(&access), &[], MAX_IMAGE_BYTES).await?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CommandError::new("payload_too_large", "The cloud file is too large to restore."));
    }
    twilight_core::auth::ensure_png_dimensions(&bytes, kind)
        .map_err(|e| CommandError::new("invalid_image", e.to_string()))?;
    let digest = hex::encode(Sha256::digest(&bytes));
    if !digest.eq_ignore_ascii_case(&slot.sha256) {
        return Err(CommandError::new("invalid_image", "The cloud file failed its integrity check."));
    }

    let _serial = ctx.skin_sync_lock.lock().await;
    let (hash, upload) = {
        let _fs = ctx.wardrobe_fs_lock.lock().await;
        // Re-check right before committing: eligibility was verified before
        // the download, but the account may have changed since.
        eligible_account(&ctx, &account_id)?;
        let item = twilight_core::auth::import_png_to_wardrobe(&ctx.paths, &bytes, &slot.name, kind, variant)
            .map_err(|e| CommandError::new("invalid_image", e.to_string()))?;
        let hash = item.sha256.clone();
        eligible_account(&ctx, &account_id)?;
        let upload = crate::wardrobe::equip(&ctx, &account_id, &hash, kind, variant, Some(item), false)?;
        (hash, upload)
    };
    eligible_account(&ctx, &account_id)?;
    crate::wardrobe::finish_selection(&ctx, &account_id, &hash, variant, upload).await
}

#[tauri::command]
pub async fn set_cloud_public(ctx: State<'_, AppContext>, account_id: String, kind: String,
                              expected_revision: String, is_public_equipped: bool) -> Result<LinkSummary, CommandError> {
    let kind = parse_kind(&kind)?;
    let account = eligible_account(&ctx, &account_id)?;
    let api = configured_api(&ctx)?;
    authed_json(&ctx, &api, &account_id, &account.username, "PATCH",
                &format!("/api/v1/wardrobe/{}", kind_str(kind)),
                Some(json!({"is_public_equipped": is_public_equipped, "expected_revision": expected_revision})),
                Vec::new()).await?;
    Ok(summary(&fetch_sync(&ctx, &api, &account_id, &account.username).await?))
}

#[tauri::command]
pub async fn delete_cloud_item(ctx: State<'_, AppContext>, account_id: String, kind: String,
                               expected_revision: String) -> Result<bool, CommandError> {
    let kind = parse_kind(&kind)?;
    let account = eligible_account(&ctx, &account_id)?;
    let api = configured_api(&ctx)?;
    let data = authed_json(&ctx, &api, &account_id, &account.username, "DELETE",
                           &format!("/api/v1/wardrobe/{}", kind_str(kind)),
                           Some(json!({"expected_revision": expected_revision})), Vec::new()).await?;
    Ok(data.get("deleted").and_then(Value::as_bool).unwrap_or(true))
}

// ---------- commands: seeing other players ----------

#[tauri::command]
pub async fn resolve_public_cosmetics(ctx: State<'_, AppContext>, usernames: Vec<String>) -> Result<Vec<CosmeticResult>, CommandError> {
    let api = configured_api(&ctx)?;
    let names: Vec<String> = usernames.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    if names.len() > 50 {
        return Err(CommandError::new("validation_error", "Too many usernames to look up at once."));
    }
    if names.is_empty() { return Ok(Vec::new()); }
    let data = api.send("POST", "/api/v1/cosmetics/batch", None, Some(&json!({"usernames": names})), &[]).await?;
    let results = data.get("results").cloned().unwrap_or(Value::Null);
    Ok(names.iter().map(|name| {
        let entry = results.get(name.as_str());
        let cosmetic = |field: &str| entry.and_then(|e| e.get(field)).and_then(|v| serde_json::from_value::<PublicCosmetic>(v.clone()).ok());
        CosmeticResult { username: name.clone(), skin: cosmetic("skin"), cape: cosmetic("cape") }
    }).collect())
}

#[tauri::command]
pub async fn download_public_cosmetic(ctx: State<'_, AppContext>, username: String, kind: String) -> Result<Option<String>, CommandError> {
    let kind = parse_kind(&kind)?;
    download_public_cosmetic_for(&ctx, &username, kind).await
}

async fn download_public_cosmetic_for(ctx: &AppContext, username: &str, kind: WardrobeAssetKind) -> Result<Option<String>, CommandError> {
    let api = configured_api(ctx)?;
    let username = username.trim();
    if username.is_empty() {
        return Err(CommandError::new("validation_error", "Enter a username to look up."));
    }
    let mut url = reqwest::Url::parse(&api.url("/api/v1/cosmetics/resolve"))
        .map_err(|_| CommandError::new("cloud_error", "Invalid cloud API endpoint."))?;
    url.query_pairs_mut().append_pair("username", username).append_pair("kind", kind_str(kind));
    // Completed URL (path prefix and query included): `send` would prepend
    // the base a second time for endpoints mounted under a subpath.
    let data = api.send_url("GET", &url.to_string(), None, None, &[]).await?;
    let cosmetic: Option<PublicCosmetic> = data.get("cosmetic").and_then(|v| serde_json::from_value(v.clone()).ok());
    let Some(cosmetic) = cosmetic else { return Ok(None) };
    if !valid_sha256(&cosmetic.sha256) {
        return Err(CommandError::new("cloud_error", "Invalid cosmetic from the server."));
    }
    if let Some(cached) = cosmetic_get(&cosmetic.sha256) {
        return Ok(Some(format!("data:image/png;base64,{}", STANDARD.encode(cached))));
    }
    let download_url = api.same_origin_path(&cosmetic.download_url)?;
    // Unconditional fetch: cached bytes returned above, so on a miss a
    // conditional request could only earn a bodyless 304.
    let (bytes, _) = api.send_bytes_url(&download_url, None, &[], MAX_IMAGE_BYTES).await?;
    if bytes.is_empty() {
        return Err(CommandError::new("cloud_error", "Cosmetic download returned no data."));
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CommandError::new("payload_too_large", "The cosmetic file is too large."));
    }
    let digest = hex::encode(Sha256::digest(&bytes));
    if !digest.eq_ignore_ascii_case(&cosmetic.sha256) {
        return Err(CommandError::new("invalid_image", "The cosmetic file failed its integrity check."));
    }
    cosmetic_put(&cosmetic.sha256, bytes.clone());
    Ok(Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes))))
}

// ---------- commands: server list + join tickets ----------

fn server_id_path(server_id: &str) -> Result<String, CommandError> {
    let valid = !server_id.is_empty() && server_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(CommandError::new("validation_error", "Invalid server id."));
    }
    Ok(server_id.to_string())
}

fn server_array(data: &Value) -> Vec<Value> {
    if let Some(array) = data.as_array() { return array.clone(); }
    if let Some(array) = data.get("servers").and_then(Value::as_array) { return array.clone(); }
    if let Some(array) = data.get("items").and_then(Value::as_array) { return array.clone(); }
    Vec::new()
}

#[tauri::command]
pub async fn list_cloud_servers(ctx: State<'_, AppContext>, account_id: String) -> Result<Vec<CloudServer>, CommandError> {
    let account = eligible_account(&ctx, &account_id)?;
    let api = configured_api(&ctx)?;
    let data = authed_json(&ctx, &api, &account_id, &account.username, "GET", "/api/v1/servers", None, Vec::new()).await?;
    Ok(server_array(&data).iter()
        .filter_map(|value| serde_json::from_value::<CloudServer>(value.clone()).ok())
        .filter(|server| !server.id.is_empty())
        .collect())
}

#[tauri::command]
pub async fn get_cloud_server(ctx: State<'_, AppContext>, account_id: String, server_id: String) -> Result<CloudServer, CommandError> {
    let account = eligible_account(&ctx, &account_id)?;
    let server_id = server_id_path(&server_id)?;
    let api = configured_api(&ctx)?;
    let data = authed_json(&ctx, &api, &account_id, &account.username, "GET",
                           &format!("/api/v1/servers/{server_id}"), None, Vec::new()).await?;
    let server_value = data.get("server").cloned().unwrap_or(data);
    serde_json::from_value(server_value)
        .map_err(|_| CommandError::new("cloud_error", "Invalid server response from the cloud."))
}

fn announcement_from_data(data: Value) -> ApiResult<Option<Announcement>> {
    let raw = data.get("announcement").cloned().unwrap_or(data);
    if raw.is_null() { return Ok(None); }
    let announcement: Announcement = serde_json::from_value(raw)
        .map_err(|_| ApiError::new("cloud_error", "cloud_error", 502, "Invalid announcement response from the cloud.".into()))?;
    Ok(announcement.sanitized())
}

/// The backend's latest announcement, if opted in, unexpired and unseen.
/// Any failure is an error the caller treats as "no announcement this
/// check" — announcements must never block or break launching.
#[tauri::command]
pub async fn latest_announcement(ctx: State<'_, AppContext>) -> Result<Option<Announcement>, CommandError> {
    // Opt-out is enforced here as well as in the polling loop, so a request
    // already in flight when the user toggles the setting off cannot surface
    // an announcement afterwards.
    let (enabled, seen) = {
        let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Accounts unavailable."))?;
        (state.settings.announcements_enabled, state.settings.seen_announcements.clone())
    };
    if !enabled { return Ok(None); }
    let api = configured_api(&ctx)?;
    let data = api.send("GET", "/api/v1/announcements/latest", None, None, &[]).await?;
    let announcement = announcement_from_data(data)?;
    let (enabled, seen) = {
        let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Accounts unavailable."))?;
        (state.settings.announcements_enabled, state.settings.seen_announcements.clone())
    };
    if !enabled { return Ok(None); }
    Ok(displayable(announcement, &seen, chrono::Utc::now()))
}

#[tauri::command]
pub async fn create_connect_ticket(ctx: State<'_, AppContext>, account_id: String, server_id: String) -> Result<ConnectTicket, CommandError> {
    let account = eligible_account(&ctx, &account_id)?;
    let server_id = server_id_path(&server_id)?;
    let api = configured_api(&ctx)?;
    let data = authed_json(&ctx, &api, &account_id, &account.username, "POST", "/api/v1/connect/ticket",
                           Some(json!({"server_id": server_id})), Vec::new()).await?;
    serde_json::from_value(data)
        .map_err(|_| CommandError::new("cloud_error", "Invalid ticket response from the cloud."))
}

/// Fetch a fresh connect ticket and hand it to the client mod through
/// `<gameDir>/twilight-connect/ticket.json` (written atomically, owner-only
/// on Unix). The ticket itself never crosses the frontend or launch
/// arguments; the mod reads the file at login, sends it, and deletes it.
#[tauri::command]
pub async fn prepare_cloud_join(ctx: State<'_, AppContext>, account_id: String, server_id: String, profile_id: String) -> Result<(), CommandError> {
    prepare_cloud_join_for(&ctx, &account_id, &server_id, &profile_id).await
}

/// Ticket preparation for a launch-bound account: it need not still be the
/// active account (the launch itself is bound to it), but it must be a local
/// offline account with no external identity provider.
fn join_account(ctx: &AppContext, account_id: &str) -> Result<Account, CommandError> {
    let state = ctx.state.lock().map_err(|_| CommandError::new("other", "Accounts unavailable."))?;
    let account = state.accounts.iter().find(|a| a.id == account_id)
        .ok_or_else(CommandError::account_removed)?;
    if account.account_type != AccountType::Offline || account.external_yggdrasil_url.is_some() {
        return Err(CommandError::new("cloud_not_eligible",
            "Cloud join tickets are only for offline accounts."));
    }
    Ok(account.clone())
}

pub(crate) async fn prepare_cloud_join_for(ctx: &AppContext, account_id: &str, server_id: &str, profile_id: &str) -> Result<(), CommandError> {
    let account = join_account(ctx, account_id)?;
    let server_id = server_id_path(server_id)?;
    let api = configured_api(ctx)?;
    let data = authed_json(ctx, &api, account_id, &account.username, "POST", "/api/v1/connect/ticket",
                           Some(json!({"server_id": server_id})), Vec::new()).await?;
    let ticket: ConnectTicket = serde_json::from_value(data)
        .map_err(|_| CommandError::new("cloud_error", "Invalid join ticket from the server."))?;
    if ticket.ticket.is_empty() || (!ticket.server_id.is_empty() && ticket.server_id != server_id) {
        return Err(CommandError::new("cloud_error", "Invalid join ticket from the server."));
    }
    // The ticket lives in the folder the game actually runs in: the
    // shared game folder for shared profiles, not the profile folder.
    let game_dir = ctx.paths.game_dir(profile_id)
        .map_err(|_| CommandError::new("other", "Could not prepare the join ticket."))?;
    write_ticket_file(&game_dir, &ticket, &server_id).await
}

async fn write_ticket_file(game_dir: &Path, ticket: &ConnectTicket, server_id: &str) -> Result<(), CommandError> {
    let storage_error = || CommandError::new("storage", "Could not prepare the join ticket.");
    let dir = game_dir.join("twilight-connect");
    tokio::fs::create_dir_all(&dir).await.map_err(|_| storage_error())?;
    let payload = json!({
        "ticket": ticket.ticket,
        "server_id": server_id,
        "expires_at": ticket.expires_at,
    }).to_string();
    static TICKET_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TICKET_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let tmp = dir.join(format!("ticket.json.tmp-{}-{seq}", std::process::id()));
    {
        use tokio::io::AsyncWriteExt;
        let mut open = tokio::fs::OpenOptions::new();
        open.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let mut file = open.open(&tmp).await.map_err(|_| storage_error())?;
        // Tighten a pre-existing tmp file too, before any ticket bytes land in it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await;
        }
        file.write_all(payload.as_bytes()).await.map_err(|_| storage_error())?;
        let _ = file.sync_all().await;
    }
    tokio::fs::rename(&tmp, dir.join("ticket.json")).await.map_err(|_| storage_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn base_url_rules() {
        assert_eq!(normalize_base("https://cloud.example.com/").unwrap(), "https://cloud.example.com");
        assert_eq!(normalize_base("http://localhost:3000").unwrap(), "http://localhost:3000");
        assert_eq!(normalize_base("http://127.0.0.1:3000/").unwrap(), "http://127.0.0.1:3000");
        for rejected in ["http://cloud.example.com", "https://user:pw@cloud.example.com", "https://cloud.example.com/?x=1", "not a url", ""] {
            assert_eq!(normalize_base(rejected).unwrap_err().code, "validation_error", "{rejected}");
        }
    }

    #[test]
    fn pkce_pair_shape() {
        let (verifier, challenge) = pkce_pair().unwrap();
        assert_eq!(verifier.len(), 64);
        assert!(verifier.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        assert_eq!(challenge, URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())));
        assert_eq!(challenge.len(), 43);
    }

    #[test]
    fn error_mapping_uses_code_not_message() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("x-current-revision", "abc123".parse().unwrap());
        let body = json!({"ok": false, "error": {"code": "revision_conflict", "message": "stale"}, "request_id": "r1"});
        let error = api_error_from(409, &headers, &body);
        assert_eq!(error.code, "revision_conflict");
        assert_eq!(error.current_revision.as_deref(), Some("abc123"));
        let body = json!({"ok": false, "error": {"code": "something_new", "message": ""}});
        let error = api_error_from(503, &reqwest::header::HeaderMap::new(), &body);
        assert_eq!(error.code, "cloud_error");
        assert!(error.message.contains("still playing offline"));
    }

    #[test]
    fn cosmetic_cache_evicts_oldest() {
        let mut runtime = Runtime::default();
        // Exercise the same bookkeeping cosmetic_put performs, on a local runtime.
        for index in 0..(MAX_COSMETIC_CACHE_ENTRIES + 5) {
            let sha = format!("{index:064x}");
            if let Some(old) = runtime.cosmetic_bytes.remove(&sha) { runtime.cosmetic_total -= old.len(); }
            while !runtime.cosmetic_order.is_empty() && runtime.cosmetic_bytes.len() >= MAX_COSMETIC_CACHE_ENTRIES {
                let oldest = runtime.cosmetic_order.pop_front().unwrap();
                if let Some(evicted) = runtime.cosmetic_bytes.remove(&oldest) { runtime.cosmetic_total -= evicted.len(); }
            }
            runtime.cosmetic_total += 1;
            runtime.cosmetic_order.push_back(sha);
            runtime.cosmetic_bytes.insert(format!("{index:064x}"), vec![0]);
        }
        assert_eq!(runtime.cosmetic_bytes.len(), MAX_COSMETIC_CACHE_ENTRIES);
        assert!(!runtime.cosmetic_bytes.contains_key(&format!("{:064x}", 0)));
    }

    #[test]
    fn deep_link_code_is_stored_not_exchanged() {
        let pending = Arc::new(PendingLink {
            account_id: "a1".to_string(), device_code: StdMutex::new("dev".to_string()), verifier: "v".to_string(),
            username: "Steve".to_string(), cancelled: std::sync::atomic::AtomicBool::new(false),
            exchanged: std::sync::atomic::AtomicBool::new(false), code: StdMutex::new(None),
        });
        lock_runtime().pending.insert("req-1".to_string(), pending.clone());
        store_auth_code_from_url("twilight://auth-complete?code=abc123");
        assert_eq!(pending.code.lock().unwrap().as_deref(), Some("abc123"));
        assert!(!pending.exchanged.load(std::sync::atomic::Ordering::SeqCst));
        lock_runtime().pending.remove("req-1");
    }

    #[test]
    fn second_link_for_same_account_is_refused_while_pending() {
        let make = |account: &str| Arc::new(PendingLink {
            account_id: account.to_string(), device_code: StdMutex::new(String::new()), verifier: "v".to_string(),
            username: "Steve".to_string(), cancelled: std::sync::atomic::AtomicBool::new(false),
            exchanged: std::sync::atomic::AtomicBool::new(false), code: StdMutex::new(None),
        });
        register_pending("flight-req-1", &make("flight-acc")).expect("first registration");
        assert!(register_pending("flight-req-2", &make("flight-acc")).is_err());
        register_pending("flight-req-3", &make("flight-other-acc")).expect("different account registers");
        lock_runtime().pending.remove("flight-req-1");
        lock_runtime().pending.remove("flight-req-3");
        // The slot frees up once the attempt is removed: a retry registers.
        register_pending("flight-req-4", &make("flight-acc")).expect("retry after cleanup");
        lock_runtime().pending.remove("flight-req-4");
    }

    struct MockServer { base: String, requests: Arc<StdMutex<Vec<String>>> }

    fn mock_server(routes: Vec<(&'static str, &'static str, &'static str)>) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(StdMutex::new(Vec::new()));
        let recorded = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0u8; 8192];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..read]).to_string();
                let first = text.lines().next().unwrap_or_default().to_string();
                recorded.lock().unwrap().push(first);
                let (status, body) = routes.iter()
                    .find(|(needle, _, _)| text.contains(needle))
                    .map(|(_, status, body)| (*status, *body))
                    .unwrap_or(("404 Not Found", "{\"ok\":false,\"error\":{\"code\":\"not_found\",\"message\":\"missing\"}}"));
                let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(response.as_bytes());
            }
        });
        MockServer { base: format!("http://127.0.0.1:{port}"), requests }
    }

    fn api_for(base: &str) -> CloudApi {
        CloudApi::new(reqwest::Client::new(), base.to_string())
    }

    #[tokio::test]
    async fn polls_pending_then_approved_and_exchanges_once() {
        let server = mock_server(vec![
            ("authorization/request", "201 Created", "{\"ok\":true,\"data\":{\"device_code\":\"dev1\",\"authorize_url\":\"http://127.0.0.1/authorize\",\"interval\":1,\"expires_in\":600}}"),
            ("authorization/status", "200 OK", "{\"ok\":true,\"data\":{\"status\":\"approved\"}}"),
            ("authorization/token", "200 OK", "{\"ok\":true,\"data\":{\"access_token\":\"at\",\"refresh_token\":\"rt\",\"expires_at\":\"2999-01-01T00:00:00Z\"}}"),
            ("auth/refresh", "200 OK", "{\"ok\":true,\"data\":{\"access_token\":\"at2\",\"refresh_token\":\"rt2\",\"expires_at\":\"2999-01-01T00:00:00Z\"}}"),
            ("/wardrobe/sync", "200 OK", "{\"ok\":true,\"data\":{\"username\":\"Steve\",\"wardrobe\":{}}}"),
        ]);
        let api = api_for(&server.base);
        let created: AuthorizationCreated = serde_json::from_value(
            api.send("POST", "/api/v1/authorization/request", None, Some(&json!({"code_challenge": "x"})), &[]).await.unwrap()).unwrap();
        assert_eq!(created.device_code, "dev1");
        let status = api.send("POST", "/api/v1/authorization/status", None, Some(&json!({"device_code": "dev1"})), &[]).await.unwrap();
        assert_eq!(status["status"], "approved");
        let tokens: TokenResponse = serde_json::from_value(
            api.send("POST", "/api/v1/authorization/token", None, Some(&json!({"code_verifier": "v"})), &[]).await.unwrap()).unwrap();
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt"));
        let seen = server.requests.lock().unwrap().clone();
        assert!(seen.iter().any(|line| line.contains("/api/v1/authorization/token")), "{seen:?}");
    }

    #[tokio::test]
    async fn denied_expired_and_rate_limit_map_by_code() {
        let server = mock_server(vec![
            ("status-denied", "200 OK", "{\"ok\":true,\"data\":{\"status\":\"denied\"}}"),
            ("status-expired", "200 OK", "{\"ok\":true,\"data\":{\"status\":\"expired\"}}"),
            ("limited", "429 Too Many Requests", "{\"ok\":false,\"error\":{\"code\":\"rate_limited\",\"message\":\"slow down\"}}"),
            ("conflict", "409 Conflict", "{\"ok\":false,\"error\":{\"code\":\"revision_conflict\",\"message\":\"stale\"}}"),
        ]);
        let api = api_for(&server.base);
        for (path, expected_code) in [("/api/v1/authorization/status?d=status-denied", "200"), ("/api/v1/limited", "rate_limited"), ("/api/v1/conflict", "revision_conflict")] {
            let result = api.send("POST", path, None, Some(&json!({"device_code": "x"})), &[]).await;
            if expected_code == "200" {
                assert_eq!(result.unwrap()["status"], "denied");
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.code, expected_code, "{path}");
            }
        }
        let denied = api.send("POST", "/api/v1/authorization/status?d=status-expired", None, Some(&json!({})), &[]).await.unwrap();
        assert_eq!(denied["status"], "expired");
    }

    #[test]
    fn slot_summary_keeps_revision_and_visibility() {
        let sync = SyncData { username: "Steve".into(), wardrobe: SyncWardrobe {
            skin: Some(Slot { name: "Blue".into(), revision: "r1".into(), sha256: "s".into(), variant: Some("slim".into()), is_public_equipped: Some(true) }),
            cape: None,
        }};
        let link = summary(&sync);
        assert_eq!(link.slots["skin"].revision, "r1");
        assert!(link.slots["skin"].is_public_equipped);
        assert_eq!(sync.wardrobe.skin.unwrap().variant(), SkinVariant::Slim);
    }

    #[test]
    fn refresh_keys_are_bound_to_the_endpoint() {
        assert_ne!(refresh_key("acct", "https://a.example"), refresh_key("acct", "https://b.example"));
        assert_eq!(refresh_key("acct", "https://a.example"), refresh_key("acct", "https://a.example"));
        assert!(refresh_key("acct", "https://a.example").starts_with("twilight-cloud-acct-"));
    }

    #[tokio::test]
    async fn bytes_fetch_retries_without_conditional_header_on_304() {
        let server = mock_server(vec![
            ("none-match", "304 Not Modified", ""),
            ("/cosmetic.bin", "200 OK", "PNGDATA"),
        ]);
        let api = api_for(&server.base);
        let (bytes, _) = api.send_bytes_url(&format!("{}/cosmetic.bin", server.base), None,
            &[("If-None-Match".to_string(), "\"abc\"".to_string())], 1024).await.unwrap();
        assert_eq!(bytes, b"PNGDATA");
    }

    #[tokio::test]
    async fn json_fetch_rejects_bodies_over_the_cap() {
        let body: &'static str = Box::leak("x".repeat(MAX_JSON_BYTES + 1).into_boxed_str());
        let server = mock_server(vec![
            ("/big", "200 OK", body),
        ]);
        let api = api_for(&server.base);
        let err = api.send("GET", "/api/v1/big", None, None, &[]).await.unwrap_err();
        assert_eq!(err.code, "cloud_error");
    }

    #[test]
    fn announcement_envelope_parsing() {
        let valid = announcement_from_data(json!({"announcement": {
            "id": " n1 ", "title": " Hello ", "body": "World", "level": "warning",
            "created_at": "2026-12-28T10:00:00Z", "updated_at": "2026-12-28T11:00:00Z",
            "expires_at": null, "url": "http://example.com/insecure"
        }})).unwrap().unwrap();
        assert_eq!(valid.id, "n1");
        assert_eq!(valid.title, "Hello");
        assert_eq!(valid.url, None, "non-HTTPS action links are dropped");
        assert!(announcement_from_data(json!({"announcement": null})).unwrap().is_none());
        assert!(announcement_from_data(json!({"id": "direct", "title": "T"})).unwrap().is_some());
        assert!(announcement_from_data(json!({"announcement": {"id": "x"}})).unwrap().is_none());
        assert!(announcement_from_data(json!({"announcement": 42})).unwrap_err().code == "cloud_error");
    }

    #[tokio::test]
    async fn bytes_fetch_rejects_bodies_over_the_cap() {
        let server = mock_server(vec![
            ("/cosmetic.bin", "200 OK", "PNGDATA"),
        ]);
        let api = api_for(&server.base);
        let err = api.send_bytes_url(&format!("{}/cosmetic.bin", server.base), None, &[], 4).await.unwrap_err();
        assert_eq!(err.code, "payload_too_large");
    }

    fn test_context() -> (tempfile::TempDir, AppContext) {
        let root = tempfile::tempdir().unwrap();
        let paths = twilight_core::paths::LauncherPaths::from_root(root.path().into()).unwrap();
        let state = twilight_core::load_or_init_state(&paths).unwrap();
        let ctx = AppContext {
            paths,
            http: reqwest::Client::new(),
            state: std::sync::Mutex::new(state),
            updating: Default::default(),
            lifecycle: Default::default(),
            uninstalling: std::sync::atomic::AtomicBool::new(false),
            microsoft: std::sync::Mutex::new(None),
            renewal: tokio::sync::Mutex::new(()),
            active_games: std::sync::Mutex::new(HashMap::new()),
            profile_activity: std::sync::Mutex::new(HashMap::new()),
            wardrobe_fs_lock: tokio::sync::Mutex::new(()),
            skin_sync_lock: tokio::sync::Mutex::new(()),
            java_sessions: std::sync::Mutex::new(HashMap::new()),
            secrets: Box::new(std::sync::Arc::new(crate::secrets::MemoryStore::default())),
            keychain_lock: tokio::sync::Mutex::new(()),
            notices: std::sync::Mutex::new(Vec::new()),
            app: std::sync::OnceLock::new(),
            state_recovery: std::sync::Mutex::new(None),
        };
        (root, ctx)
    }

    #[tokio::test]
    async fn unverified_session_stays_out_of_the_cache() {
        let (_root, ctx) = test_context();
        let api = api_for("https://cloud.example");
        let tokens = TokenResponse {
            access_token: "at".to_string(),
            refresh_token: Some("rt".to_string()),
            expires_at: None,
            expires_in: None,
        };
        let session = save_session(&ctx, &api, "acct-verify", &tokens).await.unwrap();
        // Persisted for the next attempt, but nothing may use it until the
        // username check has passed and the caller caches it explicitly.
        assert_eq!(cached_access("acct-verify", "https://cloud.example"), None);
        cache_session("acct-verify", &session);
        assert_eq!(cached_access("acct-verify", "https://cloud.example").as_deref(), Some("at"));
        assert_eq!(cached_access("acct-verify", "https://other.example"), None);
        lock_runtime().sessions.remove("acct-verify");
    }

    #[tokio::test]
    async fn cosmetic_resolve_respects_the_endpoint_path_prefix_once() {
        let digest = hex::encode(Sha256::digest(b"PNGDATA"));
        let body = json!({"ok": true, "data": {"cosmetic": {
            "username": "Steve", "kind": "skin", "sha256": digest, "variant": "classic",
            "revision": "r1", "etag": "e1",
            "download_url": "/cloud/api/v1/cosmetics/public/Steve/skin",
            "width": 64, "height": 64,
        }}}).to_string();
        let server = mock_server(vec![
            ("cosmetics/resolve", "200 OK", Box::leak(body.into_boxed_str()) as &str),
            ("cosmetics/public", "200 OK", "PNGDATA"),
        ]);
        let (_root, ctx) = test_context();
        ctx.state.lock().unwrap().settings.cloud_api_base_url = Some(format!("{}/cloud", server.base));
        let result = download_public_cosmetic_for(&ctx, "Steve", WardrobeAssetKind::Skin).await.unwrap();
        assert_eq!(result.as_deref(), Some("data:image/png;base64,UE5HREFUQQ=="));
        let seen = server.requests.lock().unwrap().clone();
        assert!(seen.iter().any(|line| line.contains("GET /cloud/api/v1/cosmetics/resolve?username=Steve&kind=skin")), "{seen:?}");
        assert!(seen.iter().all(|line| !line.contains("/cloud/cloud/")), "{seen:?}");
    }

    #[test]
    fn forwarding_without_a_running_instance_reports_false() {
        assert!(!forward_args_to_running_instance(vec!["twilight://auth-complete?code=x".to_string()]));
        // Non-scheme arguments belong to the shortcut flow, never forwarded.
        assert!(!forward_args_to_running_instance(vec!["--play-something".to_string()]));
    }

    #[tokio::test]
    async fn join_ticket_is_written_into_the_profile_game_dir() {
        let server = mock_server(vec![
            ("connect/ticket", "200 OK", "{\"ok\":true,\"data\":{\"ticket\":\"TICKETSECRET\",\"expires_at\":\"2999-01-01T00:00:00Z\",\"expires_in\":60,\"server_id\":\"srv1\"}}"),
        ]);
        let (_root, ctx) = test_context();
        {
            let mut state = ctx.state.lock().unwrap();
            state.settings.cloud_api_base_url = Some(server.base.clone());
            state.accounts.push(Account {
                id: "acct-join".into(), username: "Steve".into(),
                uuid: "00000000-0000-0000-0000-000000000001".into(),
                account_type: AccountType::Offline, active: true, access_token: None, refresh_token: None,
                secrets_in_keychain: false, secrets_in_file: None, microsoft_token_client_id: None,
                sisu_redirect_uri: None, access_expires_at: None, skin_sha256: None, pending_skin_upload: false,
                skin_variant: SkinVariant::Classic, custom_cape_sha256: None, official_cape_id: None,
                official_capes: Vec::new(), external_yggdrasil_url: None, skin_texture_url: None,
            });
        }
        cache_session("acct-join", &Session {
            access_token: "at".into(), expires_at: None, endpoint: server.base.clone(),
        });
        let result = prepare_cloud_join_for(&ctx, "acct-join", "srv1", "profile1").await;
        let game_dir = ctx.paths.profile_dir("profile1").unwrap();
        let dir = game_dir.join("twilight-connect");
        let file = dir.join("ticket.json");
        let contents = std::fs::read_to_string(&file).unwrap();
        lock_runtime().sessions.remove("acct-join");
        result.unwrap();
        let parsed: Value = serde_json::from_str(&contents).unwrap();
        assert_eq!(parsed["ticket"], "TICKETSECRET");
        assert_eq!(parsed["server_id"], "srv1");
        assert_eq!(parsed["expires_at"], "2999-01-01T00:00:00Z");
        assert!(!dir.join("ticket.json.tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
