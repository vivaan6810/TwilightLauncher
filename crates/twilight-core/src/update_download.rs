//! Stream a release into a caller-owned temporary file. Dropping this future
//! cancels the request. Only the caller can commit the verified file.
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    time::{Duration, Instant},
};

#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Progress {
    pub stage: String,
    pub downloaded: u64,
    pub total: u64,
    pub speed: f64,
}

impl Progress {
    pub fn stage(stage: &'static str, downloaded: u64, total: u64) -> Self {
        Self {
            stage: stage.into(),
            downloaded,
            total,
            speed: 0.0,
        }
    }
}

#[derive(Default)]
struct Meter {
    bytes: u64,
    speed: f64,
}

impl Meter {
    fn sample(&mut self, bytes: u64, elapsed: Duration) -> f64 {
        let rate = (bytes - self.bytes) as f64 / elapsed.as_secs_f64().max(0.001);
        self.speed = if self.bytes == 0 {
            rate
        } else {
            self.speed * 0.7 + rate * 0.3
        };
        self.bytes = bytes;
        self.speed
    }
}

pub async fn download(
    http: &Client,
    url: &str,
    total: u64,
    digest: &str,
    output: &mut (impl Write + Send),
    mut report: impl FnMut(Progress) + Send,
) -> Result<(), String> {
    if total == 0 || digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid release size or SHA-256 checksum.".into());
    }
    report(Progress::stage("connecting", 0, total));
    let mut response = tokio::time::timeout(Duration::from_secs(30), http.get(url).send())
        .await
        .map_err(|_| "Connection timed out. Check your network and retry.")?
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.without_url().to_string())?;
    let mut hash = Sha256::new();
    let mut downloaded = 0;
    let mut meter = Meter::default();
    let mut last = Instant::now();
    report(Progress::stage("downloading", 0, total));
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(45), response.chunk())
        .await
        .map_err(|_| "No data received for 45 seconds. Check your connection and retry.")?
        .map_err(|e| e.without_url().to_string())?
    {
        downloaded += chunk.len() as u64;
        if downloaded > total {
            return Err("Unexpected download length.".into());
        }
        output
            .write_all(&chunk)
            .map_err(|e| format!("Could not save update: {e}"))?;
        hash.update(&chunk);
        let elapsed = last.elapsed();
        if elapsed >= Duration::from_millis(300) || downloaded == total {
            let speed = meter.sample(downloaded, elapsed);
            report(Progress {
                stage: "downloading".into(),
                downloaded,
                total,
                speed,
            });
            last = Instant::now();
        }
    }
    if downloaded != total {
        return Err(format!(
            "Incomplete download ({downloaded} of {total} bytes). Retry the update."
        ));
    }
    report(Progress::stage("verifying", downloaded, total));
    if !hex::encode(hash.finalize()).eq_ignore_ascii_case(digest) {
        return Err("SHA-256 verification failed. The downloaded file was discarded.".into());
    }
    Ok(())
}

/// Retry transient metadata failures once, before verification or installation.
pub async fn release_response(
    http: &Client,
    url: &str,
    timeout: Duration,
) -> Result<reqwest::Response, String> {
    let request = || async {
        http.get(url)
            .timeout(timeout)
            .send()
            .await?
            .error_for_status()
    };
    let first = request().await;
    let retry = first.as_ref().is_err_and(|e| {
        e.is_connect()
            || e.is_timeout()
            || matches!(e.status().map(|s| s.as_u16()), Some(502..=504))
    });
    let result = if retry {
        tokio::time::sleep(Duration::from_millis(500)).await;
        request().await
    } else {
        first
    };
    result.map_err(|error| error.without_url().to_string())
}

#[cfg(test)]
#[tokio::test]
async fn release_retry_is_bounded_and_skips_permanent_failures() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let client = Client::builder().no_proxy().build().unwrap();
    for (codes, success) in [
        (vec![503, 200], true),
        (vec![502, 502], false),
        (vec![403], false),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/private", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for code in codes {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                while !lines.next_line().await.unwrap().unwrap().is_empty() {}
                let reply = format!(
                    "HTTP/1.1 {code} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
            listener
        });
        let result = release_response(&client, &url, Duration::from_secs(2)).await;
        let listener = tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.is_ok(), success);
        if let Err(error) = result {
            assert!(!error.contains("private"));
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speed_uses_delta_and_smooths_bursts() {
        let mut meter = Meter::default();
        assert_eq!(meter.sample(500, Duration::from_millis(500)), 1000.);
        assert_eq!(meter.sample(2500, Duration::from_secs(1)), 1300.);
    }

    #[tokio::test]
    async fn transfer_reports_real_bytes_and_rejects_invalid_payloads() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let client = Client::builder().no_proxy().build().unwrap();
        let digest = hex::encode(Sha256::digest(b"abcdef"));
        for (total, expected, valid) in [
            (6, digest.clone(), true),
            (7, digest.clone(), false),
            (5, digest, false),
            (6, "0".repeat(64), false),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/file", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                while !lines.next_line().await.unwrap().expect("incomplete request").is_empty() {}
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef",
                    )
                    .await
                    .unwrap();
            });
            let mut bytes = Vec::new();
            let mut events = Vec::new();
            let result = download(&client, &url, total, &expected, &mut bytes, |p| {
                events.push(p)
            })
            .await;
            server.await.unwrap();
            assert_eq!(result.is_ok(), valid);
            assert!(bytes.len() <= total as usize);
            if valid {
                assert_eq!(bytes, b"abcdef");
                assert_eq!(events.first().unwrap().stage, "connecting");
                assert!(events.iter().any(|e| e.downloaded == 6 && e.speed > 0.0));
                assert_eq!(events.last().unwrap().stage, "verifying");
            }
        }
    }
}
