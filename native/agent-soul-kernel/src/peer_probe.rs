use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub const MAX_PEERS: usize = 16;
pub const DEFAULT_PROBE_TIMEOUT_MS: u64 = 1500;
const MIN_PROBE_TIMEOUT_MS: u64 = 50;
const MAX_PROBE_TIMEOUT_MS: u64 = 15_000;
const CIRCUIT_OPEN_THRESHOLD: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopbackUrl {
    pub normalized: String,
    pub origin: String,
    pub host: String,
    pub host_header: String,
    pub port: u16,
    pub path_and_query: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PeerStatus {
    pub id: String,
    pub url: String,
    pub online: bool,
    #[serde(rename = "statusCode")]
    pub status_code: Option<u16>,
    #[serde(rename = "latencyMs")]
    pub latency_ms: u64,
    #[serde(rename = "consecutiveFailures")]
    pub consecutive_failures: u32,
    #[serde(rename = "lastOkAtMs")]
    pub last_ok_at_ms: Option<u64>,
    #[serde(rename = "lastError")]
    pub last_error: Option<String>,
    #[serde(rename = "checkedAtMs")]
    pub checked_at_ms: u64,
    #[serde(rename = "circuitOpen")]
    pub circuit_open: bool,
}

#[derive(Deserialize)]
pub struct PeerProbeRequest {
    pub id: Option<String>,
    pub url: String,
    #[serde(rename = "timeoutMs")]
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct ProbeOutcome {
    pub online: bool,
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

#[derive(Clone, Default)]
pub struct PeerProbeState {
    peers: Arc<RwLock<HashMap<String, PeerStatus>>>,
}

pub fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Strictly validates and parses a loopback HTTP URL to prevent SSRF.
/// Only `http://127.0.0.1`, `http://localhost`, and `http://[::1]` are permitted.
pub fn parse_loopback_http_url(raw: &str) -> Result<LoopbackUrl, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("invalid loopback url: empty or too long".to_string());
    }
    if trimmed
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7f || b == b'\\')
    {
        return Err("invalid loopback url: illegal characters".to_string());
    }
    if !trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"http://"))
    {
        return Err(
            "invalid loopback url: only http://127.0.0.1, http://localhost, http://[::1] allowed"
                .to_string(),
        );
    }

    let without_scheme = trimmed
        .get(7..)
        .ok_or_else(|| "invalid loopback url: missing authority".to_string())?;
    // Strip URL fragment (#...) if any.
    let without_frag = match without_scheme.find('#') {
        Some(idx) => without_scheme.get(..idx).unwrap_or(without_scheme),
        None => without_scheme,
    };

    let (authority, rest) = match without_frag.find(['/', '?']) {
        Some(idx) => (
            without_frag.get(..idx).unwrap_or(without_frag),
            without_frag.get(idx..).unwrap_or(""),
        ),
        None => (without_frag, ""),
    };

    if authority.is_empty() || authority.contains('@') {
        return Err("invalid loopback url: empty authority or userinfo forbidden".to_string());
    }

    let (host, display_host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some(close_idx) = after_open.find(']') else {
            return Err("invalid loopback url: unclosed IPv6 bracket".to_string());
        };
        let ipv6_host = after_open
            .get(..close_idx)
            .ok_or_else(|| "invalid loopback url: invalid IPv6 host".to_string())?;
        if ipv6_host != "::1" {
            return Err("invalid loopback url: only [::1] IPv6 loopback is allowed".to_string());
        }
        let remainder = after_open.get(close_idx + 1..).unwrap_or("");
        let port = if remainder.is_empty() {
            80u16
        } else if let Some(port_str) = remainder.strip_prefix(':') {
            parse_port(port_str)?
        } else {
            return Err("invalid loopback url: unexpected suffix after [::1]".to_string());
        };
        ("::1".to_string(), "[::1]".to_string(), port)
    } else {
        let mut parts = authority.split(':');
        let raw_host = parts.next().unwrap_or("");
        let port_part = parts.next();
        if parts.next().is_some() {
            return Err("invalid loopback url: invalid host:port format".to_string());
        }
        let lower_host = raw_host.to_ascii_lowercase();
        if lower_host != "127.0.0.1" && lower_host != "localhost" {
            return Err(
                "invalid loopback url: only loopback hosts (127.0.0.1, localhost, [::1]) allowed"
                    .to_string(),
            );
        }
        let port = match port_part {
            None => 80u16,
            Some(p) => parse_port(p)?,
        };
        (lower_host.clone(), lower_host, port)
    };

    let path_and_query = if rest.is_empty() {
        "/".to_string()
    } else if rest.starts_with('?') {
        format!("/{}", rest)
    } else {
        rest.to_string()
    };

    let host_header = if port == 80 {
        display_host.clone()
    } else {
        format!("{}:{}", display_host, port)
    };
    let origin = format!("http://{}", host_header);
    let normalized = if path_and_query == "/" && rest.is_empty() {
        origin.clone()
    } else {
        format!("{}{}", origin, path_and_query)
    };

    Ok(LoopbackUrl {
        normalized,
        origin,
        host,
        host_header,
        port,
        path_and_query,
    })
}

fn parse_port(raw: &str) -> Result<u16, String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid loopback url: invalid port".to_string());
    }
    let port: u16 = raw
        .parse()
        .map_err(|_| "invalid loopback url: port out of range".to_string())?;
    if port == 0 {
        return Err("invalid loopback url: port must be >= 1".to_string());
    }
    Ok(port)
}

/// Connects directly to the validated loopback address without external DNS resolution.
pub async fn connect_loopback(url: &LoopbackUrl, timeout: Duration) -> Result<TcpStream, String> {
    let deadline = Instant::now() + timeout;
    let stream = if url.host == "::1" {
        let addr = SocketAddr::from((Ipv6Addr::LOCALHOST, url.port));
        tokio::time::timeout(timeout, TcpStream::connect(addr))
            .await
            .map_err(|_| "connect timeout".to_string())?
            .map_err(|e| format!("connect failed: {}", e))?
    } else if url.host == "127.0.0.1" {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, url.port));
        tokio::time::timeout(timeout, TcpStream::connect(addr))
            .await
            .map_err(|_| "connect timeout".to_string())?
            .map_err(|e| format!("connect failed: {}", e))?
    } else {
        // `localhost`: try IPv4 127.0.0.1 first (zero DNS), fallback to IPv6 [::1] on refusal.
        let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, url.port));
        let half = timeout
            .checked_div(2)
            .unwrap_or(timeout)
            .max(Duration::from_millis(80))
            .min(timeout);
        match tokio::time::timeout(half, TcpStream::connect(v4)).await {
            Ok(Ok(s)) => s,
            first_err => {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return match first_err {
                        Ok(Err(e)) => Err(format!("connect failed: {}", e)),
                        Err(_) => Err("connect timeout".to_string()),
                        Ok(Ok(s)) => Ok(s),
                    };
                }
                let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, url.port));
                match tokio::time::timeout(rem, TcpStream::connect(v6)).await {
                    Ok(Ok(s)) => s,
                    _ => {
                        return match first_err {
                            Ok(Err(e)) => Err(format!("connect failed: {}", e)),
                            Err(_) => Err("connect timeout".to_string()),
                            Ok(Ok(s)) => Ok(s),
                        };
                    }
                }
            }
        }
    };

    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Parses an HTTP/1.x response status line (e.g. `HTTP/1.1 200 OK\r\n`) into its status code.
pub fn parse_http_status_code(buf: &[u8]) -> Option<u16> {
    let line_end = buf.iter().position(|&b| b == b'\n').unwrap_or(buf.len());
    let mut line = &buf[..line_end];
    if line.ends_with(b"\r") {
        line = &line[..line.len() - 1];
    }
    let text = std::str::from_utf8(line).ok()?;
    let mut parts = text.split_ascii_whitespace();
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/") {
        return None;
    }
    let code_str = parts.next()?;
    if code_str.len() != 3 || !code_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let code: u16 = code_str.parse().ok()?;
    if (100..=599).contains(&code) {
        Some(code)
    } else {
        None
    }
}

/// Non-blocking native Tokio TCP + lightweight HTTP/1.1 GET probe with strict total timeout.
pub async fn probe_http_once(url: &LoopbackUrl, timeout: Duration) -> ProbeOutcome {
    let t0 = Instant::now();
    let fut = async {
        let mut stream = connect_loopback(url, timeout).await?;
        let req = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: agent-soul-kernel/{}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
            url.path_and_query,
            url.host_header,
            env!("CARGO_PKG_VERSION")
        );
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("write failed: {}", e))?;

        let mut buf = [0u8; 512];
        let mut filled = 0usize;
        while filled < buf.len() {
            let n = stream
                .read(&mut buf[filled..])
                .await
                .map_err(|e| format!("read failed: {}", e))?;
            if n == 0 {
                break;
            }
            filled += n;
            if buf[..filled].contains(&b'\n') {
                break;
            }
        }
        if filled == 0 {
            return Err("empty response".to_string());
        }
        parse_http_status_code(&buf[..filled]).ok_or_else(|| "invalid http status line".to_string())
    };

    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(code)) => {
            let latency_ms = t0.elapsed().as_millis() as u64;
            if code < 500 {
                ProbeOutcome {
                    online: true,
                    status_code: Some(code),
                    latency_ms,
                    error: None,
                }
            } else {
                ProbeOutcome {
                    online: false,
                    status_code: Some(code),
                    latency_ms,
                    error: Some(format!("http status {}", code)),
                }
            }
        }
        Ok(Err(err)) => ProbeOutcome {
            online: false,
            status_code: None,
            latency_ms: t0.elapsed().as_millis() as u64,
            error: Some(err),
        },
        Err(_) => ProbeOutcome {
            online: false,
            status_code: None,
            latency_ms: t0.elapsed().as_millis() as u64,
            error: Some(format!("timeout after {}ms", timeout.as_millis())),
        },
    }
}

impl PeerProbeState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Microsecond lock-guarded memory snapshot of all tracked peers, sorted by id.
    pub fn snapshot(&self) -> Vec<PeerStatus> {
        let guard = self.peers.read();
        let mut list: Vec<PeerStatus> = guard.values().cloned().collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    pub fn record_probe(&self, id: String, url: String, outcome: &ProbeOutcome) -> PeerStatus {
        let now = unix_now_ms();
        let mut guard = self.peers.write();

        let (prev_failures, prev_last_ok) = guard
            .get(&id)
            .map(|p| (p.consecutive_failures, p.last_ok_at_ms))
            .unwrap_or((0, None));

        let (consecutive_failures, last_ok_at_ms, circuit_open) = if outcome.online {
            (0, Some(now), false)
        } else {
            let fails = prev_failures.saturating_add(1);
            (fails, prev_last_ok, fails >= CIRCUIT_OPEN_THRESHOLD)
        };

        if !guard.contains_key(&id) && guard.len() >= MAX_PEERS {
            if let Some(evict_id) = guard
                .iter()
                .min_by_key(|(_, v)| v.checked_at_ms)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&evict_id);
            }
        }

        let status = PeerStatus {
            id: id.clone(),
            url,
            online: outcome.online,
            status_code: outcome.status_code,
            latency_ms: outcome.latency_ms,
            consecutive_failures,
            last_ok_at_ms,
            last_error: outcome.error.clone(),
            checked_at_ms: now,
            circuit_open,
        };
        guard.insert(id, status.clone());
        status
    }

    pub async fn probe(
        &self,
        id_opt: Option<String>,
        raw_url: &str,
        timeout_ms: Option<u64>,
    ) -> Result<PeerStatus, String> {
        let parsed = parse_loopback_http_url(raw_url)?;
        let timeout = Duration::from_millis(
            timeout_ms
                .unwrap_or(DEFAULT_PROBE_TIMEOUT_MS)
                .clamp(MIN_PROBE_TIMEOUT_MS, MAX_PROBE_TIMEOUT_MS),
        );
        let outcome = probe_http_once(&parsed, timeout).await;
        let id = id_opt
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}:{}", parsed.host, parsed.port));
        Ok(self.record_probe(id, parsed.normalized, &outcome))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn test_loopback_ssrf_validation() {
        let u1 = parse_loopback_http_url("http://127.0.0.1:3080/health?v=1").expect("valid ipv4");
        assert_eq!(u1.host, "127.0.0.1");
        assert_eq!(u1.port, 3080);
        assert_eq!(u1.host_header, "127.0.0.1:3080");
        assert_eq!(u1.path_and_query, "/health?v=1");

        let u2 = parse_loopback_http_url("http://LOCALHOST:7310").expect("valid localhost");
        assert_eq!(u2.host, "localhost");
        assert_eq!(u2.port, 7310);
        assert_eq!(u2.path_and_query, "/");

        let u3 = parse_loopback_http_url("http://[::1]:8080/api/ping").expect("valid ipv6");
        assert_eq!(u3.host, "::1");
        assert_eq!(u3.host_header, "[::1]:8080");
        assert_eq!(u3.port, 8080);

        let u4 = parse_loopback_http_url("http://127.0.0.1").expect("default port 80");
        assert_eq!(u4.port, 80);
        assert_eq!(u4.host_header, "127.0.0.1");

        let blocked = [
            "",
            "https://127.0.0.1:3080/",
            "http://example.com/",
            "http://169.254.169.254/latest/meta-data/",
            "http://192.168.1.1:80/",
            "http://10.0.0.1:80/",
            "http://0.0.0.0:3080/",
            "http://127.0.0.1@evil.com/",
            "http://localhost@evil.com:80/",
            "http://127.0.0.1.evil.com/",
            "http://localhost.evil.com/",
            "http://[::ffff:127.0.0.1]:3080/",
            "http://[2001:db8::1]:80/",
            "http://127.0.0.1:0/",
            "http://127.0.0.1:99999/",
            "http://127.0.0.1:3080/a\r\nX-Inject: 1",
            "http://127.0.0.1\\@evil.com/",
            "file:///etc/passwd",
        ];
        for bad in blocked {
            assert!(
                parse_loopback_http_url(bad).is_err(),
                "expected SSRF rejection for: {:?}",
                bad
            );
        }
    }

    #[test]
    fn test_parse_http_status_code() {
        assert_eq!(parse_http_status_code(b"HTTP/1.1 200 OK\r\n"), Some(200));
        assert_eq!(
            parse_http_status_code(b"HTTP/1.0 503 Service Unavailable\r\n"),
            Some(503)
        );
        assert_eq!(parse_http_status_code(b"HTTP/1.1 404\n"), Some(404));
        assert_eq!(parse_http_status_code(b"INVALID 200 OK\r\n"), None);
        assert_eq!(parse_http_status_code(b"HTTP/1.1 999 Weird\r\n"), None);
    }

    #[test]
    fn test_peer_state_circuit_breaker_and_max_peers() {
        let state = PeerProbeState::new();
        let fail = ProbeOutcome {
            online: false,
            status_code: None,
            latency_ms: 5,
            error: Some("connect failed".to_string()),
        };
        let ok = ProbeOutcome {
            online: true,
            status_code: Some(200),
            latency_ms: 1,
            error: None,
        };

        let s1 = state.record_probe("dsh".into(), "http://127.0.0.1:3080".into(), &fail);
        assert_eq!(s1.consecutive_failures, 1);
        assert!(!s1.circuit_open);

        let s2 = state.record_probe("dsh".into(), "http://127.0.0.1:3080".into(), &fail);
        assert_eq!(s2.consecutive_failures, 2);
        assert!(!s2.circuit_open);

        let s3 = state.record_probe("dsh".into(), "http://127.0.0.1:3080".into(), &fail);
        assert_eq!(s3.consecutive_failures, 3);
        assert!(s3.circuit_open);

        let s4 = state.record_probe("dsh".into(), "http://127.0.0.1:3080".into(), &ok);
        assert!(s4.online);
        assert_eq!(s4.consecutive_failures, 0);
        assert!(!s4.circuit_open);
        assert!(s4.last_ok_at_ms.is_some());

        // Enforce strict MAX_PEERS=16 cap
        for i in 0..24 {
            state.record_probe(
                format!("peer-{}", i),
                format!("http://127.0.0.1:{}", 4000 + i),
                &ok,
            );
        }
        assert_eq!(state.snapshot().len(), MAX_PEERS);
    }

    #[tokio::test]
    async fn test_async_probe_online_and_offline() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = sock.read(&mut req_buf).await;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .await;
            }
        });

        let state = PeerProbeState::new();
        let online_res = state
            .probe(
                Some("mock-dsh".into()),
                &format!("http://127.0.0.1:{}/health", port),
                Some(1000),
            )
            .await
            .expect("probe online");
        assert!(online_res.online);
        assert_eq!(online_res.status_code, Some(200));
        assert_eq!(online_res.consecutive_failures, 0);
        assert!(!online_res.circuit_open);
        let _ = server.await;

        // Now port is closed -> probing again must record failure without panicking or blocking
        let offline_res = state
            .probe(
                Some("mock-dsh".into()),
                &format!("http://127.0.0.1:{}/health", port),
                Some(250),
            )
            .await
            .expect("probe offline");
        assert!(!offline_res.online);
        assert_eq!(offline_res.consecutive_failures, 1);
        assert!(offline_res.last_ok_at_ms.is_some());
        assert!(offline_res.last_error.is_some());
    }

    #[test]
    fn parse_loopback_http_url_handles_multibyte_utf8_without_panic() {
        for raw in [
            "你好世界http://127.0.0.1:7310",
            "🚀✨🔥http://localhost",
            "中文",
            "http://[::1]:80/你",
            "http://[::1]你好",
            "",
        ] {
            let _ = parse_loopback_http_url(raw);
        }
        assert!(parse_loopback_http_url("你好世界http://127.0.0.1:7310").is_err());
        assert!(parse_loopback_http_url("🚀✨🔥http://localhost").is_err());
        assert!(parse_loopback_http_url("http://127.0.0.1:7310/ok").is_ok());
    }
}
