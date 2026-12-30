use std::path::PathBuf;
use std::sync::Arc;
use anyhow::{Context, Result};
use base64::Engine;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::models::{Account, SkinVariant};
use crate::paths::LauncherPaths;

const AUTHLIB_INJECTOR_LATEST_API: &str =
    "https://authlib-injector.yushi.moe/artifact/latest.json";

#[derive(Debug, Deserialize)]
struct AuthlibArtifactMeta {
    download_url: String,
    checksums: AuthlibChecksums,
}

#[derive(Debug, Deserialize)]
struct AuthlibChecksums {
    sha256: String,
}

/// The textures an account already wears, fetched from Mojang before we start
/// our own endpoint. A Microsoft account's cape is not part of the profile the
/// launcher keeps, so the only way to add one without taking the skin away is to
/// carry the real one across.
#[derive(Debug, Clone, Default)]
pub struct RemoteTextures {
    pub skin: Option<String>,
    pub cape: Option<String>,
}

/// Reads the signed texture blob Mojang holds for this account. Any failure is
/// `None` rather than an error: the caller then launches the game as it would
/// have anyway, with the official textures and no custom cape.
pub async fn fetch_remote_textures(
    client: &reqwest::Client,
    uuid: &str,
    token: Option<&str>,
) -> Option<RemoteTextures> {
    let clean_uuid = uuid.replace('-', "");
    if clean_uuid.is_empty() {
        return None;
    }
    let mut request = client.get(format!(
        "https://sessionserver.mojang.com/session/minecraft/profile/{clean_uuid}"
    ));
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        request = request.bearer_auth(token);
    }
    let body: serde_json::Value = request
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let encoded = body
        .get("properties")?
        .as_array()?
        .iter()
        .find(|property| property.get("name").and_then(|name| name.as_str()) == Some("textures"))?
        .get("value")?
        .as_str()?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(encoded))
        .ok()?;
    let packed: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    let url_of = |key: &str| {
        packed
            .get("textures")
            .and_then(|textures| textures.get(key))
            .and_then(|entry| entry.get("url"))
            .and_then(|url| url.as_str())
            .map(|url| url.to_string())
    };
    let skin = url_of("SKIN");
    // Without the skin the client would show Steve even though the account has
    // one, so a half-read profile is treated as no profile at all.
    if skin.is_none() {
        return None;
    }
    Some(RemoteTextures { skin, cape: url_of("CAPE") })
}

/// Automatically downloads and verifies `authlib-injector.jar` so offline accounts
/// can render user-provided `.png` skins and capes in-game.
pub async fn ensure_authlib_injector_jar(
    client: &reqwest::Client,
    paths: &LauncherPaths,
) -> Result<PathBuf> {
    let jar_path = paths.authlib_injector_jar();
    // The digest of the copy we installed lives beside it, so a jar truncated by a
    // crash mid-download is noticed and replaced instead of failing every later launch.
    let digest_path = jar_path.with_extension("jar.sha256");
    if jar_path.exists() {
        let expected = tokio::fs::read_to_string(&digest_path).await.ok();
        if let Some(expected) = expected {
            let existing = tokio::fs::read(&jar_path).await.unwrap_or_default();
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            hasher.update(&existing);
            if hex::encode(hasher.finalize()).eq_ignore_ascii_case(expected.trim()) {
                return Ok(jar_path);
            }
        }
    }

    let meta: AuthlibArtifactMeta = client
        .get(AUTHLIB_INJECTOR_LATEST_API)
        .send()
        .await
        .context("Failed fetching authlib-injector metadata")?
        .error_for_status()?
        .json()
        .await?;

    let bytes = client
        .get(&meta.download_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual = hex::encode(hasher.finalize());
    anyhow::ensure!(
        actual.eq_ignore_ascii_case(&meta.checksums.sha256),
        "authlib-injector SHA-256 verification failed"
    );

    if let Some(parent) = jar_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    // Stage the jar and rename it in, so two launches racing for the same file can
    // never hand a half-written jar to a JVM. The staging name is unique per caller:
    // a fixed name would let simultaneous first launches overwrite each other's
    // staged download before either renames it.
    let tmp_path = jar_path.with_extension(format!("jar.download-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::write(&tmp_path, &bytes).await?;
    if jar_path.try_exists()? {
        tokio::fs::remove_file(&jar_path).await?;
    }
    tokio::fs::rename(&tmp_path, &jar_path)
        .await
        .context("Could not install authlib-injector")?;
    tokio::fs::write(&digest_path, actual.as_bytes()).await.ok();
    Ok(jar_path)
}

/// Spawns a tiny zero-overhead localhost Yggdrasil HTTP responder (`127.0.0.1:<port>`)
/// that serves the offline player's chosen `.png` skin and `.png` cape from TwilightLauncher's
/// Wardrobe directly to `-javaagent:authlib-injector.jar=http://127.0.0.1:<port>`.
pub async fn spawn_local_yggdrasil_skin_server(
    paths: LauncherPaths,
    account: Account,
    remote: RemoteTextures,
    client: reqwest::Client,
) -> Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed binding localhost Yggdrasil skin server")?;
    let addr = listener.local_addr()?;
    let base_url = format!("http://127.0.0.1:{}", addr.port());

    let shared_paths = Arc::new(paths);
    let shared_account = Arc::new(account);
    let shared_remote = Arc::new(remote);
    let shared_client = Arc::new(client);
    let base_clone = base_url.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let paths_ref = Arc::clone(&shared_paths);
            let acct_ref = Arc::clone(&shared_account);
            let remote_ref = Arc::clone(&shared_remote);
            let client_ref = Arc::clone(&shared_client);
            let url_ref = base_clone.clone();

            tokio::spawn(async move {
                let Some((headers, body)) = tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    read_http_request(&mut stream),
                )
                .await
                .ok()
                .flatten()
                else {
                    return;
                };
                let request_line = headers.lines().next().unwrap_or_default();
                let mut request_parts = request_line.split_whitespace();
                let method = request_parts.next().unwrap_or("GET").to_string();
                let path = request_parts.next().unwrap_or("/").to_string();
                let content_type = headers.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-type") {
                        Some(value.trim().to_string())
                    } else {
                        None
                    }
                });

                let clean_uuid = acct_ref.uuid.replace('-', "");

                if path == "/" || path == "/api" {
                    let meta = serde_json::json!({
                        "meta": {
                            "serverName": "TwilightLauncher Local Wardrobe",
                            "implementationName": "twilight-yggdrasil-local",
                            "implementationVersion": "1.0.1"
                        },
                        "skinDomains": ["127.0.0.1", "localhost"]
                    });
                    let _ = write_json_response(&mut stream, &meta.to_string()).await;
                } else if path.contains("/sessionserver/session/minecraft/profile/")
                    && path
                        .rsplit('/')
                        .next()
                        .map(|requested| requested.eq_ignore_ascii_case(&clean_uuid))
                        .unwrap_or(false)
                {
                    let mut textures_obj = serde_json::Map::new();
                    if let Some(skin_hash) = &acct_ref.skin_sha256 {
                        let mut skin_entry = serde_json::json!({
                            "url": format!("{url_ref}/textures/skin/{skin_hash}.png")
                        });
                        if acct_ref.skin_variant == SkinVariant::Slim {
                            skin_entry["metadata"] = serde_json::json!({ "model": "slim" });
                        }
                        textures_obj.insert("SKIN".to_string(), skin_entry);
                    } else if remote_ref.skin.is_some() {
                        // An account the launcher did not paint keeps its own skin;
                        // it is proxied so the client never looks outside us.
                        textures_obj.insert(
                            "SKIN".to_string(),
                            serde_json::json!({ "url": format!("{url_ref}/textures/remote/skin") }),
                        );
                    }
                    if let Some(cape_hash) = &acct_ref.custom_cape_sha256 {
                        textures_obj.insert(
                            "CAPE".to_string(),
                            serde_json::json!({
                                "url": format!("{url_ref}/textures/cape/{cape_hash}.png")
                            }),
                        );
                    } else if remote_ref.cape.is_some() {
                        textures_obj.insert(
                            "CAPE".to_string(),
                            serde_json::json!({ "url": format!("{url_ref}/textures/remote/cape") }),
                        );
                    }

                    let textures_payload = serde_json::json!({
                        "timestamp": chrono::Utc::now().timestamp_millis(),
                        "profileId": clean_uuid,
                        "profileName": acct_ref.username,
                        "textures": textures_obj
                    });
                    let encoded_textures = base64::engine::general_purpose::STANDARD
                        .encode(textures_payload.to_string().as_bytes());

                    let profile_resp = serde_json::json!({
                        "id": clean_uuid,
                        "name": acct_ref.username,
                        "properties": [
                            {
                                "name": "textures",
                                "value": encoded_textures
                            }
                        ]
                    });
                    let _ = write_json_response(&mut stream, &profile_resp.to_string()).await;
                } else if let Some(rest) = path.strip_prefix("/textures/skin/") {
                    let hash = rest.trim_end_matches(".png");
                    if !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()) {
                        let file_path = paths_ref.wardrobe_skins_dir().join(format!("{hash}.png"));
                        if let Ok(bytes) = tokio::fs::read(file_path).await {
                            let _ = write_png_response(&mut stream, &bytes).await;
                        } else {
                            let _ = write_not_found(&mut stream).await;
                        }
                    } else {
                        let _ = write_not_found(&mut stream).await;
                    }
                } else if let Some(rest) = path.strip_prefix("/textures/cape/") {
                    let hash = rest.trim_end_matches(".png");
                    if !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()) {
                        let file_path = paths_ref.wardrobe_capes_dir().join(format!("{hash}.png"));
                        if let Ok(bytes) = tokio::fs::read(file_path).await {
                            let _ = write_png_response(&mut stream, &bytes).await;
                        } else {
                            let _ = write_not_found(&mut stream).await;
                        }
                    } else {
                        let _ = write_not_found(&mut stream).await;
                    }
                } else if let Some(kind) = path.strip_prefix("/textures/remote/") {
                    let source = match kind {
                        "skin" => remote_ref.skin.clone(),
                        "cape" => remote_ref.cape.clone(),
                        _ => None,
                    };
                    match source {
                        Some(url) => match client_ref.get(url).send().await {
                            Ok(response) if response.status().is_success() => {
                                match response.bytes().await {
                                    Ok(bytes) => {
                                        let _ = write_png_response(&mut stream, &bytes).await;
                                    }
                                    Err(_) => {
                                        let _ = write_not_found(&mut stream).await;
                                    }
                                }
                            }
                            _ => {
                                let _ = write_not_found(&mut stream).await;
                            }
                        },
                        None => {
                            let _ = write_not_found(&mut stream).await;
                        }
                    }
                } else {
                    // Everything else is the client's own account traffic: joining a
                    // server, refreshing a session, reading the profile. A Microsoft
                    // account keeps using Mojang for that, so it is forwarded without
                    // being read. Without this, injecting a cape would break every
                    // online server the account joins.
                    // The client's URL carries our routing prefix; the host it
                    // belongs to does not. `/sessionserver/session/minecraft/join`
                    // is `/session/minecraft/join` at sessionserver.mojang.com.
                    //
                    // The prefix is stripped only when it is followed by a slash,
                    // and what is put back is a path, never an authority: with
                    // `strip_prefix("/sessionserver")` alone, a request for
                    // `/sessionserver@attacker.example/x` would have been forwarded
                    // as `https://sessionserver.mojang.com@attacker.example/x`, which
                    // is a different host entirely.
                    let (upstream, forwarded) = if let Some(rest) = path.strip_prefix("/sessionserver/") {
                        ("https://sessionserver.mojang.com", format!("/{rest}"))
                    } else if let Some(rest) = path.strip_prefix("/authserver/") {
                        ("https://authserver.mojang.com", format!("/{rest}"))
                    } else if path.starts_with('/') {
                        ("https://api.minecraftservices.com", path.clone())
                    } else {
                        let _ = write_not_found(&mut stream).await;
                        return;
                    };
                    let method = reqwest::Method::from_bytes(method.as_bytes())
                        .unwrap_or(reqwest::Method::POST);
                    let mut request = client_ref.request(method, format!("{upstream}{forwarded}"));
                    if let Some(content_type) = &content_type {
                        request = request.header("content-type", content_type);
                    }
                    if !body.is_empty() {
                        request = request.body(body.clone());
                    }
                    match request.send().await {
                        Ok(response) => {
                            let status = response.status().as_u16();
                            let text = response
                                .text()
                                .await
                                .unwrap_or_else(|_| "{}".to_string());
                            let _ =
                                write_json_response_with_status(&mut stream, status, &text).await;
                        }
                        Err(_) => {
                            let _ = write_not_found(&mut stream).await;
                        }
                    }
                }
            });
        }
    });

    Ok(base_url)
}

/// One HTTP request off the socket: the request line and headers as text, and the
/// body exactly as long as its `Content-Length` promised. The account calls that
/// get forwarded are POSTs with a JSON body, and reading only the bytes that came
/// with the headers cut those short.
async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
    // Whatever runs on this machine can reach the port, so nothing here trusts
    // the client: an oversized header or body closes the connection instead of
    // being buffered, and the caller bounds the whole exchange in time.
    const MAX_HEADER_BYTES: usize = 32 * 1024;
    const MAX_BODY_BYTES: usize = 256 * 1024;
    let mut raw: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(position) = raw
            .windows(4)
            .position(|window| window == b"\r\n\r\n".as_slice())
        {
            break position + 4;
        }
        if raw.len() > MAX_HEADER_BYTES {
            return None;
        }
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(read) => raw.extend_from_slice(&chunk[..read]),
        }
    };
    let headers = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let body_len = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    if body_len > MAX_BODY_BYTES {
        return None;
    }
    while raw.len() < header_end + body_len {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => raw.extend_from_slice(&chunk[..read]),
        }
    }
    Some((headers, raw[header_end..].to_vec()))
}

async fn write_json_response(stream: &mut tokio::net::TcpStream, body: &str) -> Result<()> {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    Ok(())
}

async fn write_json_response_with_status(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    body: &str,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Response",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    Ok(())
}

async fn write_png_response(stream: &mut tokio::net::TcpStream, bytes: &[u8]) -> Result<()> {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(bytes).await?;
    Ok(())
}

async fn write_not_found(stream: &mut tokio::net::TcpStream) -> Result<()> {
    let resp = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    stream.write_all(resp).await?;
    Ok(())
}
