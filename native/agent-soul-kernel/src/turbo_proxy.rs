use crate::current_rss_mb;
use crate::peer_probe::{
    connect_loopback, parse_loopback_http_url, probe_http_once, unix_now_ms, LoopbackUrl,
};
use axum::{
    body::Body,
    extract::State,
    http::{
        header, HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode, Uri,
    },
    routing::get,
    Json, Router,
};
use bytes::Bytes;
use http_body::{Body as HttpBody, Frame};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;

pub const DEFAULT_UPSTREAM_URL: &str = "http://127.0.0.1:3080";
pub const DEFAULT_SOUL_URL: &str = "http://127.0.0.1:7310";

const CACHE_MAX_BYTES: usize = 64 * 1024 * 1024;
const CACHE_MAX_ENTRIES: usize = 256;
const CACHE_MAX_ITEM_BYTES: usize = 4 * 1024 * 1024;
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
const WS_CONNECT_TIMEOUT: Duration = Duration::from_millis(1500);
const HEALTH_PROBE_TIMEOUT: Duration = Duration::from_millis(350);

#[derive(Deserialize)]
pub struct TurboProxyStartRequest {
    #[serde(rename = "listenPort")]
    pub listen_port: Option<u16>,
    #[serde(rename = "upstreamUrl")]
    pub upstream_url: Option<String>,
    #[serde(rename = "soulUrl")]
    pub soul_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TurboProxyStatus {
    pub running: bool,
    #[serde(rename = "listenPort")]
    pub listen_port: u16,
    #[serde(rename = "upstreamUrl")]
    pub upstream_url: String,
    #[serde(rename = "soulUrl")]
    pub soul_url: String,
    #[serde(rename = "upstreamOnline")]
    pub upstream_online: bool,
    #[serde(rename = "cacheEntries")]
    pub cache_entries: usize,
    #[serde(rename = "cacheBytes")]
    pub cache_bytes: usize,
    #[serde(rename = "cacheHits")]
    pub cache_hits: u64,
    #[serde(rename = "proxiedRequests")]
    pub proxied_requests: u64,
    #[serde(rename = "coldStartServed")]
    pub cold_start_served: u64,
}

#[derive(Clone)]
pub struct CachedAsset {
    pub body: Bytes,
    pub headers: Vec<(HeaderName, HeaderValue)>,
    pub size: usize,
    pub last_access: u64,
}

pub struct StaticLruCache {
    max_bytes: usize,
    max_entries: usize,
    max_item_bytes: usize,
    total_bytes: usize,
    tick: u64,
    entries: HashMap<String, CachedAsset>,
}

impl StaticLruCache {
    pub fn new(max_bytes: usize, max_entries: usize, max_item_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1),
            max_entries: max_entries.max(1),
            max_item_bytes: max_item_bytes.max(1),
            total_bytes: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub fn get(&mut self, key: &str) -> Option<CachedAsset> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(key)?;
        entry.last_access = tick;
        Some(entry.clone())
    }

    pub fn insert(&mut self, key: String, mut asset: CachedAsset) -> bool {
        if asset.size > self.max_item_bytes || asset.size > self.max_bytes {
            return false;
        }
        self.tick = self.tick.wrapping_add(1);
        asset.last_access = self.tick;

        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
        }

        self.total_bytes = self.total_bytes.saturating_add(asset.size);
        self.entries.insert(key, asset);

        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_access)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&evict_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.size);
            }
        }
        true
    }

    pub fn purge(&mut self) -> (usize, usize) {
        let count = self.entries.len();
        let bytes = self.total_bytes;
        self.entries.clear();
        self.total_bytes = 0;
        (count, bytes)
    }

    pub fn stats(&self) -> (usize, usize) {
        (self.entries.len(), self.total_bytes)
    }
}

/// Streams already-buffered prefix bytes before seamlessly continuing with the remaining
/// upstream `Incoming` body, preventing memory bloat if a chunked static asset exceeds 4 MiB.
struct PrefixChainBody {
    prefix: Option<Bytes>,
    tail: Incoming,
}

impl HttpBody for PrefixChainBody {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        if let Some(chunk) = self.prefix.take() {
            if !chunk.is_empty() {
                return Poll::Ready(Some(Ok(Frame::data(chunk))));
            }
        }
        Pin::new(&mut self.tail).poll_frame(cx)
    }
}

pub fn is_cacheable_static_path(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    let Some((_, ext)) = base.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "js" | "mjs" | "css" | "svg" | "png" | "webp" | "woff2" | "wasm" | "ico"
    )
}

fn has_no_store(headers: &HeaderMap) -> bool {
    headers.get_all(header::CACHE_CONTROL).iter().any(|v| {
        v.to_str()
            .map(|s| s.to_ascii_lowercase().contains("no-store"))
            .unwrap_or(false)
    })
}

fn normalize_accept_encoding(headers: &HeaderMap) -> String {
    let Some(raw) = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
    else {
        return String::new();
    };
    let lower = raw.to_ascii_lowercase();
    let mut tokens = Vec::with_capacity(4);
    for enc in ["br", "deflate", "gzip", "zstd"] {
        if lower.contains(enc) {
            tokens.push(enc);
        }
    }
    tokens.join(",")
}

fn is_hop_by_hop_header(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailers"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn collect_connection_header_names(headers: &HeaderMap) -> Vec<String> {
    let mut names = Vec::new();
    for val in headers.get_all(header::CONNECTION) {
        if let Ok(s) = val.to_str() {
            for part in s.split(',') {
                let token = part.trim().to_ascii_lowercase();
                if !token.is_empty() {
                    names.push(token);
                }
            }
        }
    }
    names
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    let has_ws = headers.get_all(header::UPGRADE).iter().any(|v| {
        v.to_str()
            .map(|s| s.eq_ignore_ascii_case("websocket"))
            .unwrap_or(false)
    });
    if !has_ws {
        return false;
    }
    headers.get_all(header::CONNECTION).iter().any(|v| {
        v.to_str()
            .map(|s| {
                s.split(',')
                    .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"))
            })
            .unwrap_or(false)
    })
}

fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_cold_start_html(upstream_url: &str, soul_url: &str) -> String {
    let safe_upstream = html_escape(upstream_url);
    let safe_soul = html_escape(soul_url);
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>DSH 正在极速唤醒 · 双核互备就绪</title>
<style>
  :root {{
    --bg-deep: #060916;
    --bg-mid: #0d1530;
    --glass: rgba(16, 25, 54, 0.62);
    --border: rgba(148, 179, 255, 0.24);
    --text-main: #eef3ff;
    --text-dim: #9fb2dc;
    --accent: #7aa2ff;
    --accent-2: #64e3d6;
    --glow: rgba(122, 162, 255, 0.35);
  }}
  * {{ box-sizing: border-box; }}
  html, body {{
    margin: 0; padding: 0; min-height: 100vh;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif;
    color: var(--text-main);
    background:
      radial-gradient(900px 520px at 18% 15%, rgba(92, 124, 250, 0.24), transparent 60%),
      radial-gradient(760px 460px at 84% 82%, rgba(56, 217, 198, 0.16), transparent 62%),
      linear-gradient(155deg, var(--bg-deep) 0%, var(--bg-mid) 52%, #131c3d 100%);
    display: flex; align-items: center; justify-content: center;
    padding: 24px;
    overflow: hidden;
  }}
  .stars {{
    position: fixed; inset: 0; pointer-events: none;
    background-image:
      radial-gradient(1.5px 1.5px at 20px 30px, rgba(255,255,255,0.7), transparent),
      radial-gradient(1.2px 1.2px at 140px 90px, rgba(166,200,255,0.65), transparent),
      radial-gradient(1.5px 1.5px at 260px 45px, rgba(255,255,255,0.55), transparent),
      radial-gradient(1px 1px at 80px 170px, rgba(114,235,222,0.55), transparent);
    background-size: 320px 220px;
    opacity: 0.45;
  }}
  .card {{
    position: relative; z-index: 1;
    width: 100%; max-width: 560px;
    background: var(--glass);
    border: 1px solid var(--border);
    border-radius: 22px;
    padding: 32px 30px 28px;
    backdrop-filter: blur(22px);
    -webkit-backdrop-filter: blur(22px);
    box-shadow: 0 24px 64px rgba(2, 6, 23, 0.58), inset 0 1px 0 rgba(255, 255, 255, 0.12);
  }}
  .badge-row {{
    display: flex; align-items: center; justify-content: space-between; gap: 12px;
    margin-bottom: 18px; font-size: 12px; color: var(--text-dim);
  }}
  .pill {{
    display: inline-flex; align-items: center; gap: 8px;
    padding: 5px 12px; border-radius: 999px;
    background: rgba(122, 162, 255, 0.14);
    border: 1px solid rgba(122, 162, 255, 0.32);
    color: #cddcff; font-weight: 600;
  }}
  .dot {{
    width: 8px; height: 8px; border-radius: 50%;
    background: var(--accent-2);
    box-shadow: 0 0 12px var(--accent-2);
    animation: pulse 1.4s ease-in-out infinite;
  }}
  @keyframes pulse {{
    0%, 100% {{ transform: scale(0.92); opacity: 0.55; }}
    50% {{ transform: scale(1.22); opacity: 1; }}
  }}
  h1 {{
    margin: 0 0 10px; font-size: 24px; line-height: 1.3; font-weight: 700;
    letter-spacing: 0.2px;
    background: linear-gradient(92deg, #ffffff 10%, #c6dcff 60%, #8ff5e8 100%);
    -webkit-background-clip: text; background-clip: text; color: transparent;
  }}
  p.desc {{
    margin: 0 0 20px; font-size: 14px; line-height: 1.65; color: var(--text-dim);
  }}
  .progress-track {{
    height: 6px; border-radius: 999px; overflow: hidden;
    background: rgba(148, 179, 255, 0.14);
    margin-bottom: 18px;
  }}
  .progress-bar {{
    height: 100%; width: 42%; border-radius: 999px;
    background: linear-gradient(90deg, var(--accent), var(--accent-2));
    box-shadow: 0 0 16px var(--glow);
    animation: slide 1.8s ease-in-out infinite;
  }}
  @keyframes slide {{
    0% {{ transform: translateX(-100%); }}
    100% {{ transform: translateX(260%); }}
  }}
  .meta {{
    display: grid; grid-template-columns: 1fr 1fr; gap: 10px;
    padding: 12px 14px; border-radius: 14px;
    background: rgba(8, 14, 32, 0.52);
    border: 1px solid rgba(148, 179, 255, 0.14);
    font-size: 12px; color: var(--text-dim);
    margin-bottom: 22px;
  }}
  .meta strong {{ display: block; color: var(--text-main); font-size: 13px; margin-top: 3px; word-break: break-all; }}
  .actions {{
    display: flex; flex-wrap: wrap; gap: 10px;
  }}
  .btn-primary {{
    flex: 1 1 260px; display: inline-flex; align-items: center; justify-content: center; gap: 8px;
    padding: 12px 18px; border-radius: 12px; text-decoration: none;
    font-size: 14px; font-weight: 600; color: #051126;
    background: linear-gradient(125deg, #98beff 0%, #6ce8da 100%);
    box-shadow: 0 10px 26px rgba(100, 227, 214, 0.25);
    transition: transform 0.15s ease, filter 0.15s ease;
  }}
  .btn-primary:hover {{ transform: translateY(-1px); filter: brightness(1.06); }}
  .btn-ghost {{
    flex: 0 0 auto; padding: 12px 16px; border-radius: 12px;
    background: rgba(148, 179, 255, 0.1);
    border: 1px solid rgba(148, 179, 255, 0.24);
    color: var(--text-main); font-size: 13px; font-weight: 500; cursor: pointer;
  }}
  .btn-ghost:hover {{ background: rgba(148, 179, 255, 0.18); }}
  .status-line {{
    margin-top: 14px; font-size: 12px; color: #8fa6d4;
    display: flex; justify-content: space-between; align-items: center;
  }}
</style>
</head>
<body>
  <div class="stars" aria-hidden="true"></div>
  <main class="card">
    <div class="badge-row">
      <span class="pill"><span class="dot"></span>Rust Turbo 双核互备接管中</span>
      <span>Agent Soul Kernel v0.3.0</span>
    </div>
    <h1>DSH 正在极速唤醒 · 双核互备就绪</h1>
    <p class="desc">
      本地 DSH 核心尚在冷启初始化，Rust 原生反向代理已接管入口并每 1.5 秒自动探活。上游就绪后将瞬间无感切入真实 DSH 界面，无需手动重试。
    </p>
    <div class="progress-track"><div class="progress-bar"></div></div>
    <div class="meta">
      <div>上游目标<strong>{safe_upstream}</strong></div>
      <div>已等待 / 探活状态<strong id="status-text">0.0s · 等待上游响应</strong></div>
    </div>
    <div class="actions">
      <a class="btn-primary" href="{safe_soul}" target="_blank" rel="noopener noreferrer">在等待期间先去 AgentSoul 原生工作台干活 →</a>
      <button class="btn-ghost" type="button" id="retry-btn">立即探活</button>
    </div>
    <div class="status-line">
      <span>HTTP 503 · Retry-After: 2 · 自动轮询 /__turbo/health</span>
      <span id="poll-count">探测 #0</span>
    </div>
  </main>
  <script>
    (function () {{
      var t0 = Date.now();
      var polls = 0;
      var statusEl = document.getElementById('status-text');
      var countEl = document.getElementById('poll-count');
      var retryBtn = document.getElementById('retry-btn');
      function fmtSec() {{ return ((Date.now() - t0) / 1000).toFixed(1) + 's'; }}
      function check() {{
        polls += 1;
        if (countEl) countEl.textContent = '探测 #' + polls;
        fetch('/__turbo/health', {{ cache: 'no-store' }})
          .then(function (r) {{ return r.json(); }})
          .then(function (d) {{
            if (d && d.upstreamOnline) {{
              if (statusEl) statusEl.textContent = fmtSec() + ' · 上游已就绪，正在无感切入...';
              window.location.reload();
            }} else {{
              if (statusEl) statusEl.textContent = fmtSec() + ' · DSH 启动中，自动重试';
            }}
          }})
          .catch(function () {{
            if (statusEl) statusEl.textContent = fmtSec() + ' · 重试探活中';
          }});
      }}
      if (retryBtn) retryBtn.addEventListener('click', check);
      setInterval(check, 1500);
      setTimeout(check, 500);
    }})();
  </script>
</body>
</html>"#
    )
}

fn prefers_json_error(req: &Request<Body>) -> bool {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return true;
    }
    if let Some(accept) = req
        .headers()
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
    {
        let lower = accept.to_ascii_lowercase();
        if lower.contains("application/json") && !lower.contains("text/html") {
            return true;
        }
    }
    false
}

fn build_cold_start_response(rt: &TurboProxyRuntime, req: &Request<Body>) -> Response<Body> {
    if prefers_json_error(req) {
        let body = json!({
            "ok": false,
            "turbo": true,
            "coldStart": true,
            "upstreamOnline": false,
            "upstreamUrl": rt.upstream.origin,
            "soulUrl": rt.soul_url,
            "error": "upstream DSH is starting up or temporarily offline",
        })
        .to_string();
        return Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .header(header::RETRY_AFTER, "2")
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-dsh-turbo-coldstart", "1")
            .body(Body::from(body))
            .unwrap_or_else(|_| Response::new(Body::empty()));
    }

    let html = render_cold_start_html(&rt.upstream.origin, &rt.soul_url);
    let body = if req.method() == Method::HEAD {
        Body::empty()
    } else {
        Body::from(html)
    };
    Response::builder()
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::RETRY_AFTER, "2")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-dsh-turbo-coldstart", "1")
        .body(body)
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn build_cached_response(asset: CachedAsset, cache_header_val: &'static str) -> Response<Body> {
    let mut builder = Response::builder().status(StatusCode::OK);
    for (k, v) in asset.headers {
        builder = builder.header(k, v);
    }
    builder = builder.header("x-dsh-turbo-cache", cache_header_val);
    builder
        .body(Body::from(asset.body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

struct TurboProxyRuntime {
    listen_port: u16,
    upstream: LoopbackUrl,
    soul_url: String,
    upstream_online: AtomicBool,
    last_probe_ms: AtomicU64,
    cache: RwLock<StaticLruCache>,
    cache_hits: AtomicU64,
    proxied_requests: AtomicU64,
    cold_start_served: AtomicU64,
}

impl TurboProxyRuntime {
    fn new(listen_port: u16, upstream: LoopbackUrl, soul_url: String) -> Self {
        Self {
            listen_port,
            upstream,
            soul_url,
            upstream_online: AtomicBool::new(false),
            last_probe_ms: AtomicU64::new(0),
            cache: RwLock::new(StaticLruCache::new(
                CACHE_MAX_BYTES,
                CACHE_MAX_ENTRIES,
                CACHE_MAX_ITEM_BYTES,
            )),
            cache_hits: AtomicU64::new(0),
            proxied_requests: AtomicU64::new(0),
            cold_start_served: AtomicU64::new(0),
        }
    }

    async fn refresh_upstream_online(&self) -> bool {
        let outcome = probe_http_once(&self.upstream, HEALTH_PROBE_TIMEOUT).await;
        self.upstream_online
            .store(outcome.online, Ordering::Release);
        self.last_probe_ms.store(unix_now_ms(), Ordering::Release);
        outcome.online
    }

    fn status(&self, running: bool) -> TurboProxyStatus {
        let (cache_entries, cache_bytes) = self.cache.read().stats();
        TurboProxyStatus {
            running,
            listen_port: self.listen_port,
            upstream_url: self.upstream.origin.clone(),
            soul_url: self.soul_url.clone(),
            upstream_online: self.upstream_online.load(Ordering::Acquire),
            cache_entries,
            cache_bytes,
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            proxied_requests: self.proxied_requests.load(Ordering::Relaxed),
            cold_start_served: self.cold_start_served.load(Ordering::Relaxed),
        }
    }
}

async fn turbo_health_handler(State(rt): State<Arc<TurboProxyRuntime>>) -> Response<Body> {
    let now = unix_now_ms();
    let last = rt.last_probe_ms.load(Ordering::Acquire);
    let online = if !rt.upstream_online.load(Ordering::Acquire) || now.saturating_sub(last) > 300 {
        rt.refresh_upstream_online().await
    } else {
        true
    };
    let (cache_entries, cache_bytes) = rt.cache.read().stats();
    let payload: Value = json!({
        "ok": true,
        "turbo": true,
        "upstreamOnline": online,
        "upstreamUrl": rt.upstream.origin,
        "soulUrl": rt.soul_url,
        "cacheHits": rt.cache_hits.load(Ordering::Relaxed),
        "cacheEntries": cache_entries,
        "cacheBytes": cache_bytes,
        "proxiedRequests": rt.proxied_requests.load(Ordering::Relaxed),
        "coldStartServed": rt.cold_start_served.load(Ordering::Relaxed),
        "rssMb": current_rss_mb(),
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(payload.to_string()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

async fn handle_websocket_proxy(
    rt: Arc<TurboProxyRuntime>,
    mut req: Request<Body>,
) -> Response<Body> {
    let stream = match connect_loopback(&rt.upstream, WS_CONNECT_TIMEOUT).await {
        Ok(s) => s,
        Err(_) => {
            rt.upstream_online.store(false, Ordering::Release);
            rt.cold_start_served.fetch_add(1, Ordering::Relaxed);
            return build_cold_start_response(&rt, &req);
        }
    };

    rt.upstream_online.store(true, Ordering::Release);
    rt.proxied_requests.fetch_add(1, Ordering::Relaxed);

    let client_on_upgrade = hyper::upgrade::on(&mut req);
    let pq = req
        .uri()
        .path_and_query()
        .map(|x| x.as_str())
        .unwrap_or("/");
    let Ok(upstream_uri) = pq.parse::<Uri>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid request uri" })),
        )
            .into_response_compat();
    };

    let mut out_builder = Request::builder()
        .method(req.method().clone())
        .uri(upstream_uri)
        .version(http::Version::HTTP_11);

    for (k, v) in req.headers() {
        if k == header::HOST {
            continue;
        }
        out_builder = out_builder.header(k, v);
    }
    out_builder = out_builder.header(header::HOST, &rt.upstream.host_header);
    let Ok(upstream_req) = out_builder.body(Body::empty()) else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": "failed to construct websocket request" })),
        )
            .into_response_compat();
    };

    let io = TokioIo::new(stream);
    let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(io).await else {
        rt.upstream_online.store(false, Ordering::Release);
        rt.cold_start_served.fetch_add(1, Ordering::Relaxed);
        return build_cold_start_response(&rt, &req);
    };
    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });

    let Ok(mut upstream_resp) = sender.send_request(upstream_req).await else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": "upstream websocket handshake failed" })),
        )
            .into_response_compat();
    };

    if upstream_resp.status() == StatusCode::SWITCHING_PROTOCOLS {
        let upstream_on_upgrade = hyper::upgrade::on(&mut upstream_resp);
        let mut resp_builder = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS);
        for (k, v) in upstream_resp.headers() {
            resp_builder = resp_builder.header(k, v);
        }
        tokio::spawn(async move {
            if let (Ok(client_up), Ok(upstream_up)) =
                tokio::join!(client_on_upgrade, upstream_on_upgrade)
            {
                let mut client_io = TokioIo::new(client_up);
                let mut upstream_io = TokioIo::new(upstream_up);
                let _ = tokio::io::copy_bidirectional(&mut client_io, &mut upstream_io).await;
            }
        });
        return resp_builder
            .body(Body::empty())
            .unwrap_or_else(|_| Response::new(Body::empty()));
    }

    // Upstream rejected upgrade (e.g., 401/403/404): forward response transparently.
    let status = upstream_resp.status();
    let resp_conn_headers = collect_connection_header_names(upstream_resp.headers());
    let mut resp_builder = Response::builder().status(status);
    for (k, v) in upstream_resp.headers() {
        let lname = k.as_str();
        if is_hop_by_hop_header(lname) || resp_conn_headers.iter().any(|c| c == lname) {
            continue;
        }
        resp_builder = resp_builder.header(k, v);
    }
    resp_builder
        .body(Body::new(upstream_resp.into_body()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

trait IntoCompatResp {
    fn into_response_compat(self) -> Response<Body>;
}

impl IntoCompatResp for (StatusCode, Json<Value>) {
    fn into_response_compat(self) -> Response<Body> {
        Response::builder()
            .status(self.0)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .body(Body::from(self.1 .0.to_string()))
            .unwrap_or_else(|_| Response::new(Body::empty()))
    }
}

async fn proxy_fallback_handler(
    State(rt): State<Arc<TurboProxyRuntime>>,
    req: Request<Body>,
) -> Response<Body> {
    if is_websocket_upgrade(req.headers()) {
        return handle_websocket_proxy(rt, req).await;
    }

    let is_get = req.method() == Method::GET;
    let cache_eligible_path = is_get && is_cacheable_static_path(req.uri().path());
    let pq = req
        .uri()
        .path_and_query()
        .map(|x| x.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());

    let cache_key = if cache_eligible_path {
        let ae = normalize_accept_encoding(req.headers());
        Some(format!("{}|{}", pq, ae))
    } else {
        None
    };

    if let Some(ref key) = cache_key {
        if let Some(hit) = rt.cache.write().get(key) {
            rt.cache_hits.fetch_add(1, Ordering::Relaxed);
            rt.proxied_requests.fetch_add(1, Ordering::Relaxed);
            return build_cached_response(hit, "HIT");
        }
    }

    let stream = match connect_loopback(&rt.upstream, UPSTREAM_CONNECT_TIMEOUT).await {
        Ok(s) => s,
        Err(_) => {
            rt.upstream_online.store(false, Ordering::Release);
            rt.cold_start_served.fetch_add(1, Ordering::Relaxed);
            return build_cold_start_response(&rt, &req);
        }
    };

    rt.upstream_online.store(true, Ordering::Release);
    rt.last_probe_ms.store(unix_now_ms(), Ordering::Release);
    rt.proxied_requests.fetch_add(1, Ordering::Relaxed);

    let Ok(upstream_uri) = pq.parse::<Uri>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid request uri" })),
        )
            .into_response_compat();
    };

    let req_method = req.method().clone();
    let prefer_json = prefers_json_error(&req);
    let orig_host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let req_conn_headers = collect_connection_header_names(req.headers());

    let (parts, body) = req.into_parts();
    let mut out_builder = Request::builder()
        .method(parts.method)
        .uri(upstream_uri)
        .version(http::Version::HTTP_11);

    for (k, v) in &parts.headers {
        let lname = k.as_str();
        if lname == "host"
            || is_hop_by_hop_header(lname)
            || req_conn_headers.iter().any(|c| c == lname)
        {
            continue;
        }
        out_builder = out_builder.header(k, v);
    }
    out_builder = out_builder
        .header(header::HOST, &rt.upstream.host_header)
        .header("x-forwarded-for", "127.0.0.1")
        .header("x-forwarded-proto", "http");
    if let Some(h) = orig_host {
        if let Ok(hv) = HeaderValue::from_str(&h) {
            out_builder = out_builder.header("x-forwarded-host", hv);
        }
    }

    let Ok(upstream_req) = out_builder.body(body) else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": "failed to build upstream request" })),
        )
            .into_response_compat();
    };

    let io = TokioIo::new(stream);
    let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(io).await else {
        rt.upstream_online.store(false, Ordering::Release);
        rt.cold_start_served.fetch_add(1, Ordering::Relaxed);
        return build_cold_start_from_flags(&rt, req_method, prefer_json);
    };
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let Ok(upstream_resp) = sender.send_request(upstream_req).await else {
        rt.upstream_online.store(false, Ordering::Release);
        rt.cold_start_served.fetch_add(1, Ordering::Relaxed);
        return build_cold_start_from_flags(&rt, req_method, prefer_json);
    };

    let status = upstream_resp.status();
    let resp_conn_headers = collect_connection_header_names(upstream_resp.headers());
    let mut filtered_headers: Vec<(HeaderName, HeaderValue)> = Vec::new();
    for (k, v) in upstream_resp.headers() {
        let lname = k.as_str();
        if is_hop_by_hop_header(lname) || resp_conn_headers.iter().any(|c| c == lname) {
            continue;
        }
        filtered_headers.push((k.clone(), v.clone()));
    }

    let content_len_ok = upstream_resp
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok())
        .map(|len| len <= CACHE_MAX_ITEM_BYTES)
        .unwrap_or(true);

    let should_try_cache = cache_key.is_some()
        && status == StatusCode::OK
        && !has_no_store(upstream_resp.headers())
        && content_len_ok;

    if should_try_cache {
        let mut incoming = upstream_resp.into_body();
        let mut buf: Vec<u8> = Vec::new();
        let mut exceeded = false;
        let mut read_err = false;

        while let Some(frame_res) = incoming.frame().await {
            match frame_res {
                Ok(frame) => {
                    if let Ok(data) = frame.into_data() {
                        if buf.len().saturating_add(data.len()) > CACHE_MAX_ITEM_BYTES {
                            buf.extend_from_slice(&data);
                            exceeded = true;
                            break;
                        }
                        buf.extend_from_slice(&data);
                    }
                }
                Err(_) => {
                    read_err = true;
                    break;
                }
            }
        }

        if read_err {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": "upstream body read error" })),
            )
                .into_response_compat();
        }

        if exceeded {
            let mut resp_builder = Response::builder().status(status);
            for (k, v) in filtered_headers {
                resp_builder = resp_builder.header(k, v);
            }
            resp_builder = resp_builder.header("x-dsh-turbo-cache", "BYPASS");
            let chain = PrefixChainBody {
                prefix: Some(Bytes::from(buf)),
                tail: incoming,
            };
            return resp_builder
                .body(Body::new(chain))
                .unwrap_or_else(|_| Response::new(Body::empty()));
        }

        let body_bytes = Bytes::from(buf);
        let size = body_bytes.len();
        // Strip Content-Length before re-adding accurate length so chunked->buffered responses match.
        let mut cache_headers: Vec<(HeaderName, HeaderValue)> = filtered_headers
            .into_iter()
            .filter(|(k, _)| k != header::CONTENT_LENGTH)
            .collect();
        if let Ok(cl) = HeaderValue::from_str(&size.to_string()) {
            cache_headers.push((header::CONTENT_LENGTH, cl));
        }

        let asset = CachedAsset {
            body: body_bytes,
            headers: cache_headers,
            size,
            last_access: 0,
        };
        if let Some(key) = cache_key {
            rt.cache.write().insert(key, asset.clone());
        }
        return build_cached_response(asset, "MISS");
    }

    let mut resp_builder = Response::builder().status(status);
    for (k, v) in filtered_headers {
        resp_builder = resp_builder.header(k, v);
    }
    if cache_eligible_path {
        resp_builder = resp_builder.header("x-dsh-turbo-cache", "BYPASS");
    }
    resp_builder
        .body(Body::new(upstream_resp.into_body()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn build_cold_start_from_flags(
    rt: &TurboProxyRuntime,
    method: Method,
    prefer_json: bool,
) -> Response<Body> {
    if prefer_json {
        let body = json!({
            "ok": false,
            "turbo": true,
            "coldStart": true,
            "upstreamOnline": false,
            "upstreamUrl": rt.upstream.origin,
            "soulUrl": rt.soul_url,
            "error": "upstream DSH is starting up or temporarily offline",
        })
        .to_string();
        return Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .header(header::RETRY_AFTER, "2")
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-dsh-turbo-coldstart", "1")
            .body(Body::from(body))
            .unwrap_or_else(|_| Response::new(Body::empty()));
    }
    let html = render_cold_start_html(&rt.upstream.origin, &rt.soul_url);
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(html)
    };
    Response::builder()
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::RETRY_AFTER, "2")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-dsh-turbo-coldstart", "1")
        .body(body)
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

struct RunningProxy {
    runtime: Arc<TurboProxyRuntime>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    server_handle: tokio::task::JoinHandle<()>,
    probe_handle: tokio::task::JoinHandle<()>,
}

#[derive(Clone, Default)]
pub struct TurboProxyManager {
    inner: Arc<AsyncMutex<Option<RunningProxy>>>,
    active_runtime: Arc<RwLock<Option<Arc<TurboProxyRuntime>>>>,
}

impl TurboProxyManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start(
        &self,
        listen_port: u16,
        upstream_raw: &str,
        soul_raw: Option<&str>,
    ) -> Result<TurboProxyStatus, String> {
        let upstream = parse_loopback_http_url(upstream_raw)
            .map_err(|e| format!("invalid upstreamUrl: {}", e))?;
        let soul_str = soul_raw
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SOUL_URL);
        let soul =
            parse_loopback_http_url(soul_str).map_err(|e| format!("invalid soulUrl: {}", e))?;

        let mut guard = self.inner.lock().await;
        if let Some(prev) = guard.take() {
            *self.active_runtime.write() = None;
            stop_running_proxy(prev).await;
        }

        let listener = TcpListener::bind(("127.0.0.1", listen_port))
            .await
            .map_err(|e| format!("bind 127.0.0.1:{} failed: {}", listen_port, e))?;
        let actual_port = listener
            .local_addr()
            .map_err(|e| format!("local_addr failed: {}", e))?
            .port();

        let runtime = Arc::new(TurboProxyRuntime::new(
            actual_port,
            upstream,
            soul.normalized,
        ));
        let _ = runtime.refresh_upstream_online().await;

        let (shutdown_tx, mut shutdown_rx_srv) = tokio::sync::watch::channel(false);
        let mut shutdown_rx_probe = shutdown_tx.subscribe();

        let probe_rt = runtime.clone();
        let probe_handle = tokio::spawn(async move {
            loop {
                let wait = if probe_rt.upstream_online.load(Ordering::Acquire) {
                    Duration::from_secs(5)
                } else {
                    Duration::from_millis(1500)
                };
                let should_probe = tokio::select! {
                    _ = tokio::time::sleep(wait) => true,
                    res = shutdown_rx_probe.changed() => {
                        match res {
                            Ok(()) => !*shutdown_rx_probe.borrow_and_update(),
                            Err(_) => false,
                        }
                    }
                };
                if !should_probe {
                    break;
                }
                let _ = probe_rt.refresh_upstream_online().await;
            }
        });

        let app = Router::new()
            .route("/__turbo/health", get(turbo_health_handler))
            .fallback(proxy_fallback_handler)
            .with_state(runtime.clone());

        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx_srv.wait_for(|v| *v).await;
                })
                .await;
        });

        let status = runtime.status(true);
        *self.active_runtime.write() = Some(runtime.clone());
        *guard = Some(RunningProxy {
            runtime,
            shutdown_tx,
            server_handle,
            probe_handle,
        });
        Ok(status)
    }

    pub async fn stop(&self) -> TurboProxyStatus {
        let mut guard = self.inner.lock().await;
        *self.active_runtime.write() = None;
        if let Some(prev) = guard.take() {
            let snap = prev.runtime.status(false);
            stop_running_proxy(prev).await;
            snap
        } else {
            default_stopped_status()
        }
    }

    pub fn status(&self) -> TurboProxyStatus {
        let guard = self.active_runtime.read();
        match guard.as_ref() {
            Some(rt) => rt.status(true),
            None => default_stopped_status(),
        }
    }

    pub fn purge(&self) -> (usize, usize) {
        let guard = self.active_runtime.read();
        match guard.as_ref() {
            Some(rt) => rt.cache.write().purge(),
            None => (0, 0),
        }
    }
}

fn default_stopped_status() -> TurboProxyStatus {
    TurboProxyStatus {
        running: false,
        listen_port: 0,
        upstream_url: String::new(),
        soul_url: String::new(),
        upstream_online: false,
        cache_entries: 0,
        cache_bytes: 0,
        cache_hits: 0,
        proxied_requests: 0,
        cold_start_served: 0,
    }
}

async fn stop_running_proxy(prev: RunningProxy) {
    let _ = prev.shutdown_tx.send(true);
    let RunningProxy {
        server_handle,
        probe_handle,
        ..
    } = prev;
    let probe_abort = probe_handle.abort_handle();
    let server_abort = server_handle.abort_handle();
    if tokio::time::timeout(Duration::from_millis(800), probe_handle)
        .await
        .is_err()
    {
        probe_abort.abort();
    }
    if tokio::time::timeout(Duration::from_millis(1200), server_handle)
        .await
        .is_err()
    {
        server_abort.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    fn make_asset(size: usize) -> CachedAsset {
        CachedAsset {
            body: Bytes::from(vec![b'x'; size]),
            headers: vec![(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/javascript"),
            )],
            size,
            last_access: 0,
        }
    }

    #[test]
    fn test_static_cache_extension_detection() {
        for p in [
            "/assets/app.js",
            "/assets/mod.mjs",
            "/style.CSS",
            "/logo.svg",
            "/img.png",
            "/pic.webp",
            "/font.woff2",
            "/core.wasm",
            "/favicon.ico",
        ] {
            assert!(is_cacheable_static_path(p), "expected cacheable: {}", p);
        }
        for p in [
            "/",
            "/index.html",
            "/api/chat",
            "/ws",
            "/data.json",
            "/noext",
        ] {
            assert!(!is_cacheable_static_path(p), "expected uncacheable: {}", p);
        }
    }

    #[test]
    fn test_static_lru_cache_hit_and_eviction() {
        let mut cache = StaticLruCache::new(100, 3, 60);
        assert!(cache.insert("a.js".into(), make_asset(40)));
        assert!(cache.insert("b.js".into(), make_asset(40)));
        assert_eq!(cache.stats(), (2, 80));

        // Touch a.js so b.js becomes LRU
        assert!(cache.get("a.js").is_some());

        // Inserting c.js (40 bytes) exceeds 100-byte budget -> must evict b.js, keep a.js
        assert!(cache.insert("c.js".into(), make_asset(40)));
        assert_eq!(cache.stats(), (2, 80));
        assert!(cache.get("a.js").is_some());
        assert!(cache.get("c.js").is_some());
        assert!(cache.get("b.js").is_none());

        // Oversized item (> 60 bytes max_item_bytes) must be rejected without disturbing cache
        assert!(!cache.insert("huge.js".into(), make_asset(61)));
        assert_eq!(cache.stats(), (2, 80));

        // Entry count cap (max_entries = 3)
        let mut c2 = StaticLruCache::new(1024, 2, 512);
        assert!(c2.insert("k1".into(), make_asset(10)));
        assert!(c2.insert("k2".into(), make_asset(10)));
        assert!(c2.get("k1").is_some());
        assert!(c2.insert("k3".into(), make_asset(10)));
        assert_eq!(c2.stats(), (2, 20));
        assert!(c2.get("k2").is_none());

        let (purged_cnt, purged_bytes) = c2.purge();
        assert_eq!((purged_cnt, purged_bytes), (2, 20));
        assert_eq!(c2.stats(), (0, 0));
    }

    #[test]
    fn test_cold_start_html_escapes_urls_and_contains_auto_poll() {
        let html =
            render_cold_start_html("http://127.0.0.1:3080", "http://127.0.0.1:7310/?x=<script>");
        assert!(html.contains("DSH 正在极速唤醒"));
        assert!(html.contains("/__turbo/health"));
        assert!(html.contains("AgentSoul 原生工作台"));
        assert!(!html.contains("?x=<script>"));
        assert!(html.contains("?x=&lt;script&gt;"));
    }

    #[tokio::test]
    async fn test_turbo_proxy_cold_start_and_ws_upgrade_and_cache() {
        // Pick an unused port by binding and immediately dropping a listener
        let unused_l = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let upstream_port = unused_l.local_addr().expect("addr").port();
        drop(unused_l);

        let mgr = TurboProxyManager::new();
        // Reject non-loopback upstream (SSRF guard)
        assert!(mgr.start(0, "http://example.com:80", None).await.is_err());

        let st = mgr
            .start(
                0,
                &format!("http://127.0.0.1:{}", upstream_port),
                Some("http://127.0.0.1:7310"),
            )
            .await
            .expect("start proxy");
        assert!(st.running);
        assert!(st.listen_port > 0);
        assert!(!st.upstream_online);

        // 1. Cold-start HTML takeover (HTTP 503 + Retry-After: 2)
        let mut s = TcpStream::connect(("127.0.0.1", st.listen_port))
            .await
            .expect("connect proxy");
        s.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .expect("write");
        let mut raw = String::new();
        s.read_to_string(&mut raw).await.expect("read");
        assert!(
            raw.starts_with("HTTP/1.1 503"),
            "got: {}",
            &raw[..raw.len().min(120)]
        );
        assert!(raw.to_ascii_lowercase().contains("retry-after: 2"));
        assert!(raw.contains("DSH 正在极速唤醒"));

        // 2. /__turbo/health reports upstreamOnline: false
        let mut sh = TcpStream::connect(("127.0.0.1", st.listen_port))
            .await
            .expect("connect health");
        sh.write_all(
            b"GET /__turbo/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await
        .expect("write");
        let mut raw_h = String::new();
        sh.read_to_string(&mut raw_h).await.expect("read");
        assert!(raw_h.contains("\"upstreamOnline\":false"));
        assert!(raw_h.contains("\"turbo\":true"));

        // 3. Spin up a raw TCP mock upstream supporting WebSocket 101 full-duplex echo
        let ws_listener = TcpListener::bind(("127.0.0.1", upstream_port))
            .await
            .expect("rebind upstream");
        let ws_srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = ws_listener.accept().await {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                if req_str.to_ascii_lowercase().contains("upgrade: websocket") {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: test-accept\r\n\r\n",
                        )
                        .await;
                    let mut ping = [0u8; 64];
                    if let Ok(rn) = sock.read(&mut ping).await {
                        if rn > 0 {
                            let _ = sock.write_all(&ping[..rn]).await;
                        }
                    }
                }
            }
        });

        let mut ws_client = TcpStream::connect(("127.0.0.1", st.listen_port))
            .await
            .expect("connect ws");
        ws_client
            .write_all(
                b"GET /ws?token=xyz HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            )
            .await
            .expect("write ws upgrade");
        let mut resp_buf = [0u8; 512];
        let n = ws_client.read(&mut resp_buf).await.expect("read 101");
        let hdr = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(
            hdr.starts_with("HTTP/1.1 101"),
            "expected 101, got: {}",
            hdr
        );
        assert!(hdr.contains("test-accept"));

        // Send raw bytes through the upgraded full-duplex tunnel and confirm echo!
        ws_client
            .write_all(b"hello-duplex-ws")
            .await
            .expect("write payload");
        let mut echo_buf = [0u8; 64];
        let en = ws_client.read(&mut echo_buf).await.expect("read echo");
        assert_eq!(&echo_buf[..en], b"hello-duplex-ws");
        drop(ws_client);
        let _ = ws_srv.await;

        let stopped = mgr.stop().await;
        assert!(!stopped.running);
    }
}
