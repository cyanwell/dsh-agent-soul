//! HTTP 传输层：hyper + rustls(ring)。负责超时、取消，以及把失败分成「发出前」「发出后」两类（DESIGN.md §2.11）。
//!
//! - 连接阶段（DNS、TCP、TLS 握手、连接超时）失败 → `BeforeSend`，可以重试；
//! - 连接建好之后的失败（等响应头超时、连接被重置、响应读到一半断了）→ `AfterSend`，结果不明，不重试；
//! - 取消 → `Cancelled`。
//!
//! DNS 解析可替换（测试里用假的），并且可以挂一个地址过滤：模型探测用它在**连接时**再拦一遍云元数据地址，
//! 防止「校验时解析到正常地址、连接时解析到元数据地址」这种绕过。

use std::error::Error as StdError;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method, Request, Uri};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::Name;
use hyper_util::rt::TokioExecutor;
use tokio_util::sync::CancellationToken;

use crate::error::{LlmError, SendPhase, safe_error_text};

/// DNS 查询。
pub trait Lookup: Send + Sync + 'static {
    fn lookup(&self, host: String) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>>;
}

/// 系统解析（Android 上走 bionic 的 getaddrinfo）。
pub struct SystemLookup;

impl Lookup for SystemLookup {
    fn lookup(&self, host: String) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> {
        Box::pin(async move { Ok(tokio::net::lookup_host((host.as_str(), 0)).await?.map(|a| a.ip()).collect()) })
    }
}

/// 连接前的地址过滤：返回 `Some(原因)` 表示不许连这个地址。
pub type AddrGuard = fn(IpAddr) -> Option<&'static str>;

/// hyper 用的解析器。
#[derive(Clone)]
pub struct Resolver {
    lookup: Arc<dyn Lookup>,
    guard: Option<AddrGuard>,
}

impl Resolver {
    pub fn new(lookup: Arc<dyn Lookup>, guard: Option<AddrGuard>) -> Self {
        Self { lookup, guard }
    }

    pub fn system() -> Self {
        Self::new(Arc::new(SystemLookup), None)
    }

    /// 解析并过滤（探测前的校验也用它）。
    pub async fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        let ips = self.lookup.lookup(host.to_string()).await?;
        if let Some(guard) = self.guard {
            for ip in &ips {
                if let Some(why) = guard(*ip) {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("域名解析命中受限地址：{why}")));
                }
            }
        }
        if ips.is_empty() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "域名解析没有结果"));
        }
        Ok(ips)
    }
}

impl tower_service::Service<Name> for Resolver {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let me = self.clone();
        Box::pin(async move {
            let ips = me.resolve(name.as_str()).await?;
            Ok(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)).collect::<Vec<_>>().into_iter())
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    /// TCP 连接。
    pub connect: Duration,
    /// 发出请求后等响应头。
    pub headers: Duration,
    /// 两块响应数据之间最长间隔（思考型模型开头可能要想很久，给得宽一些）。
    pub idle: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self { connect: Duration::from_secs(15), headers: Duration::from_secs(120), idle: Duration::from_secs(180) }
    }
}

type HyperClient = Client<HttpsConnector<HttpConnector<Resolver>>, Full<Bytes>>;

/// 一个 HTTP 客户端（连接池在里面，克隆很便宜）。
#[derive(Clone)]
pub struct Http {
    client: HyperClient,
    pub timeouts: Timeouts,
}

/// 发出去了、拿到了响应头。
pub struct Sent {
    pub status: u16,
    pub headers: HeaderMap,
    body: Incoming,
    idle: Duration,
}

/// 读响应体时超出上限。
#[derive(Debug)]
pub struct TooLarge;

pub(crate) fn error_chain(e: &(dyn StdError + 'static)) -> String {
    let mut parts = vec![e.to_string()];
    let mut cur = e.source();
    while let Some(s) = cur {
        let msg = s.to_string();
        if !parts.iter().any(|p| p.contains(&msg)) {
            parts.push(msg);
        }
        cur = s.source();
    }
    safe_error_text(&parts.join("："))
}

impl Http {
    pub fn new(tls: rustls::ClientConfig, resolver: Resolver, timeouts: Timeouts) -> Self {
        let mut http = HttpConnector::new_with_resolver(resolver);
        http.enforce_http(false);
        http.set_connect_timeout(Some(timeouts.connect));
        http.set_nodelay(true);
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .wrap_connector(http);
        let client = Client::builder(TokioExecutor::new()).pool_idle_timeout(Duration::from_secs(30)).build(https);
        Self { client, timeouts }
    }

    /// 发一个请求，等到响应头。
    pub async fn send(
        &self,
        method: Method,
        url: &str,
        headers: Vec<(HeaderName, HeaderValue)>,
        body: Bytes,
        cancel: &CancellationToken,
    ) -> Result<Sent, LlmError> {
        let uri: Uri = url
            .parse()
            .map_err(|_| LlmError::Network { phase: SendPhase::BeforeSend, detail: "地址不合法".into() })?;
        let mut builder = Request::builder().method(method).uri(uri);
        for (k, v) in headers {
            builder = builder.header(k, v);
        }
        builder = builder.header(http::header::USER_AGENT, HeaderValue::from_static(concat!("AgentSoul-Mobile/", env!("CARGO_PKG_VERSION"))));
        let req = builder
            .body(Full::new(body))
            .map_err(|e| LlmError::Network { phase: SendPhase::BeforeSend, detail: format!("请求组装失败：{e}") })?;
        let fut = tokio::time::timeout(self.timeouts.headers, self.client.request(req));
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(LlmError::Cancelled),
            r = fut => r,
        };
        let resp = match resp {
            Err(_) => {
                return Err(LlmError::Network { phase: SendPhase::AfterSend, detail: format!("等响应超时（{} 秒）", self.timeouts.headers.as_secs()) });
            }
            Ok(Err(e)) => {
                let phase = if e.is_connect() { SendPhase::BeforeSend } else { SendPhase::AfterSend };
                return Err(LlmError::Network { phase, detail: error_chain(&e) });
            }
            Ok(Ok(r)) => r,
        };
        let (parts, body) = resp.into_parts();
        Ok(Sent { status: parts.status.as_u16(), headers: parts.headers, body, idle: self.timeouts.idle })
    }
}

impl Sent {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// 下一块响应数据；读完返回 None。中途断开、两块之间超时都算「发出后结果不明」。
    pub async fn next_chunk(&mut self, cancel: &CancellationToken) -> Result<Option<Bytes>, LlmError> {
        loop {
            let frame = tokio::select! {
                _ = cancel.cancelled() => return Err(LlmError::Cancelled),
                f = tokio::time::timeout(self.idle, self.body.frame()) => f,
            };
            match frame {
                Err(_) => {
                    return Err(LlmError::Network { phase: SendPhase::AfterSend, detail: format!("响应中断：{} 秒没有新数据", self.idle.as_secs()) });
                }
                Ok(None) => return Ok(None),
                Ok(Some(Err(e))) => {
                    return Err(LlmError::Network { phase: SendPhase::AfterSend, detail: format!("响应读到一半断了：{}", error_chain(&e)) });
                }
                Ok(Some(Ok(f))) => {
                    if let Ok(data) = f.into_data() {
                        return Ok(Some(data));
                    }
                    // trailers 之类，跳过
                }
            }
        }
    }

    /// 读完整个响应体，最多 `limit` 字节；超了返回 `Ok(Err(TooLarge))`。
    pub async fn read_limited(mut self, limit: usize, cancel: &CancellationToken) -> Result<Result<Vec<u8>, TooLarge>, LlmError> {
        let mut out = Vec::new();
        while let Some(chunk) = self.next_chunk(cancel).await? {
            if out.len() + chunk.len() > limit {
                return Ok(Err(TooLarge));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(Ok(out))
    }

    /// 错误响应的正文（最多 256KB，多了截断），读失败就当空串。
    pub async fn error_text(self, cancel: &CancellationToken) -> String {
        match self.read_limited(256 * 1024, cancel).await {
            Ok(Ok(b)) => String::from_utf8_lossy(&b).into_owned(),
            Ok(Err(TooLarge)) => "[error body truncated >256KB]".into(),
            Err(_) => String::new(),
        }
    }
}
