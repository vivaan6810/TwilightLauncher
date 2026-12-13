use std::{sync::Arc, time::Duration};
use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn decode_chunked(mut body: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut decoded = Vec::new();
    loop {
        let Some(line_end) = body.windows(2).position(|window| window == b"\r\n") else {
            return Ok(None);
        };
        let size = std::str::from_utf8(&body[..line_end])?.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size, 16).context("Invalid chunk size")?;
        body = &body[line_end + 2..];
        if size == 0 {
            // A zero chunk is followed by either an empty trailer or trailer headers.
            return Ok((body.starts_with(b"\r\n") || body.windows(4).any(|window| window == b"\r\n\r\n"))
                .then_some(decoded));
        }
        let end = size.checked_add(2).context("Chunk is too large")?;
        if body.len() < end {
            return Ok(None);
        }
        decoded.extend_from_slice(&body[..size]);
        anyhow::ensure!(&body[size..end] == b"\r\n", "Invalid chunk terminator");
        body = &body[end..];
    }
}

/// The reason phrase for an upstream status. The numeric code is what authlib reads;
/// sending "OK" beside every error only makes the local traffic confusing to debug.
fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Status",
    }
}

pub struct VaultedSession {
    /// Random placeholder token given to `--accessToken` so the real token never enters JVM memory
    pub placeholder_token: String,
    /// `-Dminecraft.api.session.host=...` JVM property routing session joins to 127.0.0.1
    pub jvm_session_host_arg: String,
    listener: tokio::task::JoinHandle<()>,
}

impl Drop for VaultedSession {
    fn drop(&mut self) { self.listener.abort(); }
}

/// The broker only answers the two lookups the game performs. Forwarding every
/// single-slash GET turned the launcher into a general proxy that any web page
/// could reach on 127.0.0.1.
fn read_only_session_lookup(path: &str) -> bool {
    let path = path
        .strip_prefix("/sessionserver")
        .unwrap_or(path);
    path.starts_with("/session/minecraft/profile/")
        || path == "/session/minecraft/hasJoined"
        || path.starts_with("/session/minecraft/hasJoined?")
}

/// Spawns a local 127.0.0.1 session-join broker in the launcher process.
/// The JVM only receives `TWILIGHT_VAULTED_<uuid>`. When joining an online server,
/// authlib contacts this broker on `/session/minecraft/join`, which swaps in the real
/// Microsoft `accessToken` and forwards to `https://sessionserver.mojang.com`.
pub async fn spawn_token_vault_broker(
    client: reqwest::Client,
    real_access_token: String,
) -> Result<VaultedSession> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed binding Token Vault localhost broker")?;
    let port = listener.local_addr()?.port();
    let placeholder = format!("TWILIGHT_VAULTED_{}", uuid::Uuid::new_v4().simple());
    let expected_placeholder = Arc::new(placeholder.clone());
    let secret_token = Arc::new(real_access_token);
    let http_client = Arc::new(client);

    let listener = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            let mut stream = tokio::select! {
                connection = listener.accept(), if connections.len() < 32 => match connection {
                    Ok((stream, _)) => stream,
                    Err(_) => break,
                },
                _ = connections.join_next(), if !connections.is_empty() => continue,
            };
            let expected = Arc::clone(&expected_placeholder);
            let real_tok = Arc::clone(&secret_token);
            let req_client = Arc::clone(&http_client);

            connections.spawn(async move {
                let mut raw_bytes = Vec::with_capacity(4096);
                let mut chunk = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                let mut chunked = false;
                let read_deadline = tokio::time::Instant::now() + Duration::from_secs(5);

                loop {
                    let Ok(Ok(n)) = tokio::time::timeout_at(read_deadline, stream.read(&mut chunk)).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    raw_bytes.extend_from_slice(&chunk[..n]);
                    if raw_bytes.len() > 65536 {
                        return;
                    }
                    if header_end.is_none() {
                        if let Some(pos) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr_str = String::from_utf8_lossy(&raw_bytes[..pos]);
                            for line in hdr_str.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse::<usize>().unwrap_or(0);
                                    } else if k.trim().eq_ignore_ascii_case("transfer-encoding") {
                                        chunked = v.split(',').any(|value| value.trim().eq_ignore_ascii_case("chunked"));
                                    }
                                }
                            }
                            header_end = Some(pos + 4);
                        }
                    }
                    if let Some(end) = header_end {
                        let complete = if chunked {
                            decode_chunked(&raw_bytes[end..]).is_ok_and(|body| body.is_some())
                        } else {
                            raw_bytes.len() >= end.saturating_add(content_len)
                        };
                        if complete {
                            break;
                        }
                    }
                }

                if raw_bytes.is_empty() {
                    return;
                }
                let raw = String::from_utf8_lossy(&raw_bytes);
                let first_line = raw.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                let body = header_end.and_then(|end| {
                    if chunked { decode_chunked(&raw_bytes[end..]).ok().flatten() }
                    else { Some(raw_bytes[end..].to_vec()) }
                }).unwrap_or_default();

                if method == "POST" && path.ends_with("/session/minecraft/join") {
                    if let Ok(mut payload) = serde_json::from_slice::<serde_json::Value>(&body) {
                        let provided = payload["accessToken"].as_str().unwrap_or("");
                        if provided == expected.as_str() {
                            payload["accessToken"] =
                                serde_json::Value::String((*real_tok).clone());
                            let upstream = req_client
                                .post("https://sessionserver.mojang.com/session/minecraft/join")
                                .json(&payload)
                                .timeout(Duration::from_secs(12))
                                .send()
                                .await;

                            if let Ok(resp) = upstream {
                                let status = resp.status().as_u16();
                                let header = format!(
                                    "HTTP/1.1 {status} {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                    reason(status)
                                );
                                let _ = stream.write_all(header.as_bytes()).await;
                            } else {
                                let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                            }
                            return;
                        }
                    }
                    let _ = stream
                        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                        .await;
                } else if method == "GET" && read_only_session_lookup(path) {
                    // Forward read-only profile/hasJoined lookups transparently to Mojang
                    let upstream_url = format!("https://sessionserver.mojang.com{path}");
                    let profile = async {
                        let response = req_client.get(&upstream_url).timeout(Duration::from_secs(12)).send().await?;
                        Ok::<_, reqwest::Error>((response.status().as_u16(), response.bytes().await?))
                    };
                    if let Ok((status, bytes)) = profile.await {
                        let header = format!(
                            "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            reason(status),
                            bytes.len()
                        );
                        let _ = stream.write_all(header.as_bytes()).await;
                        let _ = stream.write_all(&bytes).await;
                        return;
                    }
                    let _ = stream
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                        .await;
                } else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });

    Ok(VaultedSession {
        placeholder_token: placeholder,
        listener,
        jvm_session_host_arg: format!("-Dminecraft.api.session.host=http://127.0.0.1:{port}"),
    })
}

#[cfg(test)]
mod tests {
    use super::decode_chunked;

    #[test]
    fn forwards_only_session_lookups() {
        use super::read_only_session_lookup;
        assert!(read_only_session_lookup("/session/minecraft/profile/abc"));
        assert!(read_only_session_lookup(
            "/sessionserver/session/minecraft/profile/abc"
        ));
        assert!(read_only_session_lookup(
            "/session/minecraft/hasJoined?username=a&serverId=b"
        ));
        assert!(!read_only_session_lookup("/"));
        assert!(!read_only_session_lookup("/session/minecraft/join"));
        assert!(!read_only_session_lookup("/../etc/passwd"));
    }

    #[test]
    fn decodes_complete_chunked_body() {
        let body = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        assert_eq!(decode_chunked(body).unwrap(), Some(b"Wikipedia".to_vec()));
    }

    #[test]
    fn waits_for_incomplete_chunked_body() {
        assert_eq!(decode_chunked(b"4\r\nWiki\r\n5\r\nped").unwrap(), None);
    }
}
