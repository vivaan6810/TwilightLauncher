use std::{sync::Arc, time::Duration};
use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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
                                    }
                                }
                            }
                            header_end = Some(pos + 4);
                        }
                    }
                    if let Some(end) = header_end {
                        if raw_bytes.len() >= end.saturating_add(content_len) {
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

                let body_str = raw.split("\r\n\r\n").nth(1).unwrap_or("");

                if method == "POST" && path.ends_with("/session/minecraft/join") {
                    if let Ok(mut payload) = serde_json::from_str::<serde_json::Value>(body_str) {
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
                                    "HTTP/1.1 {status} OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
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
                } else if method == "GET" && path.starts_with('/') && !path.starts_with("//") {
                    // Forward read-only profile/hasJoined lookups transparently to Mojang
                    let upstream_url = format!("https://sessionserver.mojang.com{path}");
                    let profile = async {
                        let response = req_client.get(&upstream_url).timeout(Duration::from_secs(12)).send().await?;
                        Ok::<_, reqwest::Error>((response.status().as_u16(), response.bytes().await?))
                    };
                    if let Ok((status, bytes)) = profile.await {
                        let header = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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
