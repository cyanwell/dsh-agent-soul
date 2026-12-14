//! 测试用的本地 HTTP/1.1 服务器：按脚本回 JSON、SSE（分块编码）、读完请求就断开、一直不回，也能套上 TLS。
//! 每个收到的请求都记下来（方法、路径、请求头、正文），供断言请求体。
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use zeroize::Zeroizing;

use soul_llm::LlmError;
use soul_llm::client::KeySource;

#[derive(Debug, Clone)]
pub struct Captured {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Captured {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    pub fn last_role(&self) -> String {
        let j = self.json();
        let msgs = j["messages"].as_array().cloned().unwrap_or_default();
        msgs.last().and_then(|m| m["role"].as_str()).unwrap_or("").to_string()
    }
}

pub enum Reply {
    /// 普通响应（带 Content-Length）。
    Status { status: u16, content_type: &'static str, body: Vec<u8>, extra: Vec<(&'static str, String)> },
    /// 200 + SSE，分块编码，每块之间停 `delay`。
    Sse { chunks: Vec<String>, delay: Duration },
    /// 200 + SSE，发完这几块就直接断开（不发结束块）：流读到一半断了。
    SseThenDrop { chunks: Vec<String> },
    /// 读完请求就关连接，一个字节都不回。
    CloseWithoutResponse,
    /// 读完请求就不动了（等响应头超时）。
    Hang,
}

pub fn json_reply(status: u16, v: Value) -> Reply {
    Reply::Status { status, content_type: "application/json", body: v.to_string().into_bytes(), extra: vec![] }
}

pub fn text_reply(status: u16, s: &str) -> Reply {
    Reply::Status { status, content_type: "text/plain", body: s.as_bytes().to_vec(), extra: vec![] }
}

/// 一段 openai 流：逐个文字增量，最后一块带 usage，再 [DONE]。
pub fn sse_text(parts: &[&str]) -> Reply {
    let mut chunks: Vec<String> = parts
        .iter()
        .map(|p| format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": p}}]})))
        .collect();
    chunks.push(format!("data: {}\n\n", json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": parts.len(), "total_tokens": 5 + parts.len()}})));
    chunks.push("data: [DONE]\n\n".into());
    Reply::Sse { chunks, delay: Duration::ZERO }
}

/// 非流式的 openai 回复。
pub fn openai_json(text: &str) -> Reply {
    json_reply(200, json!({"choices": [{"message": {"role": "assistant", "content": text}}], "usage": {"prompt_tokens": 3, "completion_tokens": 1}}))
}

pub type Handler = dyn Fn(&Captured, usize) -> Reply + Send + Sync;

pub struct Mock {
    pub url: String,
    pub port: u16,
    pub requests: Arc<Mutex<Vec<Captured>>>,
    pub hits: Arc<AtomicUsize>,
}

impl Mock {
    pub fn captured(&self) -> Vec<Captured> {
        self.requests.lock().unwrap().clone()
    }

    pub fn bodies(&self) -> Vec<Value> {
        self.captured().iter().map(Captured::json).collect()
    }

    pub fn count(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

async fn read_request<S: AsyncRead + Unpin>(s: &mut S) -> Option<Captured> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let first: Vec<&str> = lines.next()?.split(' ').collect();
    let mut headers = HashMap::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Some(Captured { method: first.first()?.to_string(), path: first.get(1)?.to_string(), headers, body })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 | 302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

pub async fn serve_conn<S: AsyncRead + AsyncWrite + Unpin>(mut s: S, handler: Arc<Handler>, requests: Arc<Mutex<Vec<Captured>>>, hits: Arc<AtomicUsize>) {
    let Some(req) = read_request(&mut s).await else { return };
    let seq = hits.fetch_add(1, Ordering::SeqCst);
    requests.lock().unwrap().push(req.clone());
    match handler(&req, seq) {
        Reply::Status { status, content_type, body, extra } => {
            let mut head = format!("HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n", reason(status), body.len());
            for (k, v) in extra {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            head.push_str("\r\n");
            let _ = s.write_all(head.as_bytes()).await;
            let _ = s.write_all(&body).await;
            let _ = s.shutdown().await;
        }
        Reply::Sse { chunks, delay } => {
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            let _ = s.write_all(head.as_bytes()).await;
            for c in chunks {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let _ = s.write_all(format!("{:x}\r\n", c.len()).as_bytes()).await;
                let _ = s.write_all(c.as_bytes()).await;
                let _ = s.write_all(b"\r\n").await;
                let _ = s.flush().await;
            }
            let _ = s.write_all(b"0\r\n\r\n").await;
            let _ = s.shutdown().await;
        }
        Reply::SseThenDrop { chunks } => {
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            let _ = s.write_all(head.as_bytes()).await;
            for c in chunks {
                let _ = s.write_all(format!("{:x}\r\n{c}\r\n", c.len()).as_bytes()).await;
                let _ = s.flush().await;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(s);
        }
        Reply::CloseWithoutResponse => drop(s),
        Reply::Hang => {
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }
}

/// 起一个明文 HTTP 服务器。
pub async fn start(handler: impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler: Arc<Handler> = Arc::new(handler);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let hits = Arc::new(AtomicUsize::new(0));
    let (h, r, c) = (handler.clone(), requests.clone(), hits.clone());
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { break };
            tokio::spawn(serve_conn(sock, h.clone(), r.clone(), c.clone()));
        }
    });
    Mock { url: format!("http://127.0.0.1:{port}"), port, requests, hits }
}

/// 找一个没人监听的端口（连上去会被拒绝）。
pub fn closed_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// 默认的 HTTP 客户端（系统 DNS、生产 TLS 配置），超时可调。
pub fn http(timeouts: soul_llm::http::Timeouts) -> soul_llm::http::Http {
    soul_llm::http::Http::new(soul_llm::tls_client_config().unwrap(), soul_llm::http::Resolver::system(), timeouts)
}

/// 指向 `base` 的单供应商客户端；key 引用是 `keystore:<id>`（在 `keys` 里有就有 key）。
pub fn client(
    base: &str,
    id: &str,
    model: &str,
    stream: bool,
    keys: Arc<MapKeys>,
    timeouts: soul_llm::http::Timeouts,
) -> soul_llm::LlmClient {
    soul_llm::LlmClient::with_http(settings_for(base, id, model, "openai", stream), keys, http(timeouts))
}

/// 同 [`client`]，协议可选（`openai` / `anthropic` / `gemini`）。
pub fn client_proto(base: &str, id: &str, model: &str, protocol: &str, stream: bool, keys: Arc<MapKeys>) -> soul_llm::LlmClient {
    soul_llm::LlmClient::with_http(settings_for(base, id, model, protocol, stream), keys, http(soul_llm::http::Timeouts::default()))
}

/// 单供应商的客户端配置。
pub fn settings_for(base: &str, id: &str, model: &str, protocol: &str, stream: bool) -> soul_llm::ClientSettings {
    soul_llm::ClientSettings {
        provider: id.into(),
        model: Some(model.into()),
        stream,
        providers: vec![soul_llm::profile::ProviderConfig {
            id: id.into(),
            protocol: Some(protocol.into()),
            base_url: Some(base.into()),
            model: Some(model.into()),
            key_ref: Some(format!("keystore:{id}")),
            enabled: true,
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// 测试用的密钥来源：引用 → key。
#[derive(Default)]
pub struct MapKeys(pub Mutex<HashMap<String, String>>);

impl MapKeys {
    pub fn with(pairs: &[(&str, &str)]) -> Arc<Self> {
        Arc::new(Self(Mutex::new(pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())))
    }
}

impl KeySource for MapKeys {
    fn reveal(&self, key_ref: &str) -> Result<Option<Zeroizing<String>>, LlmError> {
        Ok(self.0.lock().unwrap().get(key_ref).cloned().map(Zeroizing::new))
    }
}
