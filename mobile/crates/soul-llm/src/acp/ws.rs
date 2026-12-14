//! ACP 的 WebSocket 传输（RFD「Streamable HTTP & WebSocket Transport」的 WS 部分）：[`WsLink`]。
//!
//! - **地址**：局域网 `ws://IP:端口/api/acp/ws`（明文，只收局域网私有 IP 字面量，debug 构建可放行回环）；
//!   隧道 `wss://主机名/api/acp/ws`。地址里不许带用户名密码、查询串、片段：凭证只走请求头，不进网址和日志。
//!   路径省略时用电脑端 ACP 适配器的 [`DEFAULT_PATH`]（`/api/acp/ws`）；别的路径（比如 RFD 的 `/acp`）照写就行。
//! - **鉴权**：默认 `Authorization: Bearer <凭证>`（电脑端适配器的约定）；头名、前缀都能换（[`TokenHeader::new`]）。
//! - **TLS**：TCP 走我们的 [`Resolver`]，TLS 用 rustls + ring。给了证书钉（服务器证书公钥 SPKI 的 SHA-256，base64）就只认钉，
//!   不再信系统根证书，也不看主机名和有效期（用户自己隧道上的自签证书）；没给钉就按 webpki-roots 和主机名校验。
//!   不设 ALPN：WebSocket 只走 HTTP/1.1。
//! - **握手**：HTTP/1.1 升级我们自己用 hyper 做（读得到非 101 应答的状态码和 JSON 里的 `code`），
//!   tokio-websockets 只管分帧和掩码。不带 `Origin`。鉴权头由 [`WsAuth`] 给，每次连接（含重连）现取。
//!   101 应答里的 `Acp-Connection-Id` 记下来给日志看；`Set-Cookie` 记进这个 [`WsLink`] 的 cookie 罐，
//!   之后的连接（重连）带上：RFD 要求客户端支持 cookie，服务端靠它做会话粘滞。cookie 只在内存里。
//! - **分帧**：一个文本帧一条 JSON-RPC 消息；二进制帧丢掉（RFD）；单条上限 [`MAX_FRAME_BYTES`]。
//! - **保活**：每 [`WsOptions::ping_interval`] 发一次 Ping；超过 [`WsOptions::ping_timeout`] 收不到对端任何帧，
//!   就判连接已死，关掉，流状态记 `Io("心跳超时…")`。对端的 Ping 由库自动回 Pong。
//! - **关闭**：客户端丢掉发送端就发关闭帧（1000）并等对端回（最多 2 秒）；对端正常关闭（1000 / 没带码）不算错，
//!   其余关闭码、没有关闭帧就断了，都记进流状态。
//!
//! 每次 `connect` 都是一条新连接，断线重连靠反复调它（见 [`super::remote`]）。

use std::future::poll_fn;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use bytes::Bytes;
use futures_core::Stream;
use futures_sink::Sink;
use http::header::{CONNECTION, COOKIE, HOST, HeaderMap, HeaderName, HeaderValue, SET_COOKIE, UPGRADE, USER_AGENT};
use http::{Request, StatusCode, Uri};
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_websockets::{ClientBuilder, CloseCode, Limits, Message, WebSocketStream};
use zeroize::Zeroizing;

use super::transport::{AcpLink, AcpStream, CHANNEL, MAX_FRAME_BYTES, StreamStatus, TransportError};
use crate::error::{LlmError, safe_error_text};
use crate::http::{Resolver, error_chain};
use crate::link::{BoxFuture, LinkError, TOKEN_HEADER, is_lan_ip};

/// 路径省略时用的端点：电脑端 ACP 适配器的 WebSocket 端点（RFD 的示例是 `/acp`，地址里写明就行）。
pub const DEFAULT_PATH: &str = "/api/acp/ws";
/// 101 应答里的连接 id（RFD）。
pub const CONNECTION_ID_HEADER: &str = "acp-connection-id";
/// 非 101 应答体最多读这么多（找里面的 `code`）。
const MAX_ERROR_BODY: usize = 64 * 1024;
/// 主动关闭时等对端回关闭帧的时间。
const CLOSE_GRACE: Duration = Duration::from_secs(2);
/// cookie 罐的上限。
const MAX_COOKIES: usize = 16;
const MAX_COOKIE_BYTES: usize = 4096;
/// RFC 6455 握手用的固定 GUID。
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn invalid(code: &'static str, field: &'static str, detail: impl Into<String>) -> LinkError {
    LinkError::Invalid { code, field, detail: detail.into() }
}

// —— 地址 ——

/// 校验地址时的规矩。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WsPolicy {
    /// `ws://` 也放行回环地址（只在 debug 构建和测试里开）。
    pub allow_loopback: bool,
    /// `wss://` 必须带证书钉（主会话定；默认不强制）。
    pub require_pin: bool,
}

/// 校验过的 WebSocket 地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsTarget {
    url: String,
    uri: Uri,
    secure: bool,
    host: String,
    ip: Option<IpAddr>,
    port: u16,
    pin: Option<[u8; 32]>,
}

impl WsTarget {
    /// 解析并校验地址和证书钉。错误码（`LinkError::Invalid`，soul-ffi 照 `link` 的映射报给界面）：
    /// - `LINK_URL_INVALID`（url）：不是 `ws://` / `wss://`（`http(s)://` 也是：Streamable HTTP 还没做）；带了用户名密码、查询串或片段；
    /// - `LINK_ADDRESS_NOT_LAN`（url）：`ws://` 的主机不是局域网私有 IP 字面量（`allow_loopback` 时放行回环）；
    /// - `LINK_PIN_REQUIRED`（pin）：`require_pin` 时 `wss://` 没带钉；
    /// - `LINK_PIN_INVALID`（pin）：钉不是 32 字节的 base64（可带 `sha256/` 前缀），或者 `ws://` 也带了钉。
    pub fn parse(url: &str, pin: Option<&str>, policy: WsPolicy) -> Result<Self, LinkError> {
        let raw = url.trim();
        const EXAMPLE: &str = "例如 ws://192.168.1.20:8898/api/acp/ws 或 wss://主机名/api/acp/ws";
        if raw.contains('#') {
            return Err(invalid("LINK_URL_INVALID", "url", "地址里不能带 #片段"));
        }
        let uri: Uri = raw.parse().map_err(|_| invalid("LINK_URL_INVALID", "url", format!("地址格式不对，{EXAMPLE}")))?;
        let secure = match uri.scheme_str().map(str::to_ascii_lowercase).as_deref() {
            Some("ws") => false,
            Some("wss") => true,
            Some("http" | "https") => {
                return Err(invalid("LINK_URL_INVALID", "url", "Streamable HTTP 还没做，请用 ws://（局域网）或 wss://（隧道）"));
            }
            _ => return Err(invalid("LINK_URL_INVALID", "url", format!("地址要以 ws:// 或 wss:// 开头，{EXAMPLE}"))),
        };
        let auth = uri.authority().ok_or_else(|| invalid("LINK_URL_INVALID", "url", format!("地址里没有主机，{EXAMPLE}")))?;
        if auth.as_str().contains('@') {
            return Err(invalid("LINK_URL_INVALID", "url", "地址里不能带用户名或密码：凭证走请求头，不放进网址"));
        }
        if uri.query().is_some() {
            return Err(invalid("LINK_URL_INVALID", "url", "地址里不能带查询参数：凭证走请求头，不放进网址，免得进日志"));
        }
        let host = auth.host().trim_start_matches('[').trim_end_matches(']').to_string();
        if host.is_empty() {
            return Err(invalid("LINK_URL_INVALID", "url", format!("地址里没有主机，{EXAMPLE}")));
        }
        let ip: Option<IpAddr> = host.parse().ok();
        let port = match auth.port_u16() {
            Some(0) => return Err(invalid("LINK_URL_INVALID", "url", "端口不能是 0")),
            Some(p) => p,
            None if secure => 443,
            None => 80,
        };
        let pin = match pin.map(str::trim).filter(|p| !p.is_empty()) {
            None => None,
            Some(p) => Some(parse_pin(p)?),
        };
        if secure {
            if policy.require_pin && pin.is_none() {
                return Err(invalid("LINK_PIN_REQUIRED", "pin", "隧道地址（wss://）要带电脑端证书的钉（SHA-256，base64）"));
            }
        } else {
            let Some(ip_addr) = ip else {
                return Err(invalid("LINK_ADDRESS_NOT_LAN", "url", "ws:// 是明文，只收局域网 IP 地址，不收主机名；出局域网请用 wss://"));
            };
            if !is_lan_ip(&ip_addr, policy.allow_loopback) {
                return Err(invalid(
                    "LINK_ADDRESS_NOT_LAN",
                    "url",
                    "ws:// 是明文，只收局域网私有地址（10.x、172.16–31.x、192.168.x、IPv6 fc00::/7）；出局域网请用 wss://",
                ));
            }
            if pin.is_some() {
                return Err(invalid("LINK_PIN_INVALID", "pin", "ws:// 没有证书，不能钉；要钉证书请用 wss://"));
            }
        }
        let path = match uri.path() {
            "" | "/" => DEFAULT_PATH,
            p => p,
        };
        let shown_host = match ip {
            Some(IpAddr::V6(v6)) => format!("[{v6}]"),
            Some(IpAddr::V4(v4)) => v4.to_string(),
            None => host.to_ascii_lowercase(),
        };
        let url = format!("{}://{shown_host}:{port}{path}", if secure { "wss" } else { "ws" });
        let uri: Uri = url.parse().map_err(|_| invalid("LINK_URL_INVALID", "url", format!("地址格式不对，{EXAMPLE}")))?;
        Ok(Self { url, uri, secure, host: shown_host.trim_start_matches('[').trim_end_matches(']').to_string(), ip, port, pin })
    }

    /// 规范化后的地址（带端口和路径）。
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn is_secure(&self) -> bool {
        self.secure
    }
    /// 明文（`ws://`）：界面照现有的明文提示。
    pub fn plaintext(&self) -> bool {
        !self.secure
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn pin(&self) -> Option<&[u8; 32]> {
        self.pin.as_ref()
    }

    /// `Host` 头：默认端口省略（同浏览器）。
    fn host_header(&self) -> String {
        let h = match self.ip {
            Some(IpAddr::V6(v6)) => format!("[{v6}]"),
            _ => self.host.clone(),
        };
        if self.port == if self.secure { 443 } else { 80 } { h } else { format!("{h}:{}", self.port) }
    }

    fn path(&self) -> &str {
        self.uri.path()
    }
}

/// 证书钉：base64（标准字母表，带不带 `=` 都行）的 32 字节，可带 `sha256/` 前缀。
pub fn parse_pin(s: &str) -> Result<[u8; 32], LinkError> {
    let s = s.trim();
    let b64 = s.strip_prefix("sha256/").unwrap_or(s);
    let bytes = STANDARD.decode(b64).or_else(|_| STANDARD_NO_PAD.decode(b64)).map_err(|_| invalid("LINK_PIN_INVALID", "pin", "证书钉要是 base64"))?;
    bytes.try_into().map_err(|_| invalid("LINK_PIN_INVALID", "pin", "证书钉要是 SHA-256（32 字节）"))
}

/// 钉的标准写法（base64，带 `=`）。
pub fn format_pin(pin: &[u8; 32]) -> String {
    STANDARD.encode(pin)
}

/// 一张证书（DER）的钉：公钥 SPKI（含外层 SEQUENCE）的 SHA-256。电脑端显示钉、测试里算钉都用它。
pub fn pin_of_cert(der: &[u8]) -> Result<[u8; 32], String> {
    let cert = CertificateDer::from(der);
    spki_sha256(&cert).map_err(|e| format!("证书解析不了：{e:?}"))
}

fn spki_sha256(cert: &CertificateDer<'_>) -> Result<[u8; 32], webpki::Error> {
    let ee = webpki::EndEntityCert::try_from(cert)?;
    let spki = ee.subject_public_key_info();
    let d = ring::digest::digest(&ring::digest::SHA256, spki.as_ref());
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    Ok(out)
}

/// 钉住证书：只认服务器证书公钥的 SHA-256；握手签名照常用证书里的公钥验。
#[derive(Debug)]
struct PinVerifier {
    pin: [u8; 32],
    algs: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match spki_sha256(end_entity) {
            Ok(got) if got == self.pin => Ok(ServerCertVerified::assertion()),
            // 只有钉住时会用到这个错误，tls_error 据此认出「钉不符」
            Ok(_) => Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)),
            Err(_) => Err(rustls::Error::InvalidCertificate(CertificateError::BadEncoding)),
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

fn client_tls(pin: Option<[u8; 32]>) -> Result<rustls::ClientConfig, LlmError> {
    match pin {
        None => crate::tls_client_config(),
        Some(pin) => {
            let provider = crate::crypto_provider();
            let algs = provider.signature_verification_algorithms;
            Ok(rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| LlmError::Tls(e.to_string()))?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(PinVerifier { pin, algs }))
                .with_no_client_auth())
        }
    }
}

// —— 鉴权 ——

/// 握手时加的请求头（鉴权）。具体格式等电脑端定，所以留成钩子。每次连接（含自动重连）都现取，方便换凭证。
pub trait WsAuth: Send + Sync {
    fn headers(&self) -> Result<Vec<(HeaderName, HeaderValue)>, String>;
}

/// 不许鉴权钩子设的请求头：握手自己要设的、和 CSRF 判断有关的。
fn header_allowed(name: &HeaderName) -> bool {
    let n = name.as_str();
    !matches!(n, "host" | "origin" | "connection" | "upgrade" | "content-length" | "transfer-encoding") && !n.starts_with("sec-websocket-")
}

/// 把凭证放进一个请求头：`<头名>: <前缀><凭证>`。凭证只在内存里，用完清零；调试输出不带凭证。
pub struct TokenHeader {
    name: HeaderName,
    prefix: String,
    token: Zeroizing<String>,
}

impl std::fmt::Debug for TokenHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TokenHeader({}: {}***)", self.name, self.prefix)
    }
}

impl TokenHeader {
    /// 通用写法。头名不合法、或者是握手自己要设的（Host、Origin、Connection、Upgrade、Content-Length、Sec-WebSocket-*），报错。
    pub fn new(name: &str, prefix: &str, token: Zeroizing<String>) -> Result<Self, String> {
        let name = HeaderName::from_bytes(name.trim().as_bytes()).map_err(|_| format!("请求头名不合法：{name}"))?;
        if !header_allowed(&name) {
            return Err(format!("这个请求头由握手自己设，不能拿来放凭证：{name}"));
        }
        Ok(Self { name, prefix: prefix.to_string(), token })
    }

    /// `X-Chat-Token: <凭证>`：和现在的手机通道一样（契约草案 §1.3，待电脑端确认）。
    pub fn chat_token(token: Zeroizing<String>) -> Self {
        Self { name: HeaderName::from_static(TOKEN_HEADER), prefix: String::new(), token }
    }

    /// `Authorization: Bearer <凭证>`。
    pub fn bearer(token: Zeroizing<String>) -> Self {
        Self { name: http::header::AUTHORIZATION, prefix: "Bearer ".into(), token }
    }
}

impl WsAuth for TokenHeader {
    fn headers(&self) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
        let value = Zeroizing::new(format!("{}{}", self.prefix, self.token.as_str()));
        let mut v = HeaderValue::from_str(&value).map_err(|_| "凭证里有不能放进请求头的字符".to_string())?;
        v.set_sensitive(true);
        Ok(vec![(self.name.clone(), v)])
    }
}

// —— cookie 罐 ——

/// 只管一个端点、只在内存里的最小 cookie 罐（RFD 要求客户端存下并回传服务端设的 cookie）。
/// 只认 `名=值`；`Max-Age<=0` 表示删除；带 `Secure` 的只在 wss 上收；Domain / Path / Expires 不看（单一端点、只活在内存里）。
#[derive(Debug, Default)]
struct CookieJar {
    items: Vec<(String, String)>,
}

impl CookieJar {
    fn absorb(&mut self, headers: &HeaderMap, secure: bool) {
        for v in headers.get_all(SET_COOKIE) {
            let Ok(s) = v.to_str() else { continue };
            let mut parts = s.split(';');
            let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { continue };
            let (name, value) = (name.trim(), value.trim());
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={}".contains(&b)) {
                continue;
            }
            let (mut delete, mut secure_only) = (false, false);
            for attr in parts {
                let (k, v) = attr.split_once('=').map(|(k, v)| (k.trim(), v.trim())).unwrap_or((attr.trim(), ""));
                if k.eq_ignore_ascii_case("max-age") && v.parse::<i64>().is_ok_and(|n| n <= 0) {
                    delete = true;
                }
                if k.eq_ignore_ascii_case("secure") {
                    secure_only = true;
                }
            }
            if secure_only && !secure {
                continue;
            }
            self.items.retain(|(n, _)| n != name);
            if !delete && self.items.len() < MAX_COOKIES && name.len() + value.len() <= MAX_COOKIE_BYTES {
                self.items.push((name.to_string(), value.to_string()));
            }
        }
    }

    fn header_text(&self) -> Option<String> {
        (!self.items.is_empty()).then(|| self.items.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "))
    }
}

// —— 连接 ——

#[derive(Debug, Clone)]
pub struct WsOptions {
    /// 解析 + TCP + TLS + 升级，一共最多等这么久。
    pub connect_timeout: Duration,
    /// 多久发一次 Ping。
    pub ping_interval: Duration,
    /// 多久收不到对端任何帧就判连接已死（默认约两次 Ping 没回音）。
    pub ping_timeout: Duration,
    /// 单条消息上限。
    pub max_message: usize,
    /// 握手时的 User-Agent（通用客户端名，不带设备信息）。
    pub user_agent: Option<String>,
}

impl Default for WsOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            ping_interval: Duration::from_secs(20),
            ping_timeout: Duration::from_secs(50),
            max_message: MAX_FRAME_BYTES,
            user_agent: Some("agentsoul-mobile".into()),
        }
    }
}

/// WebSocket 上的 ACP 传输。可以反复 `connect`，每次一条新连接；cookie 罐跨连接保留。
pub struct WsLink {
    target: WsTarget,
    auth: Option<Arc<dyn WsAuth>>,
    resolver: Resolver,
    tls: Option<Arc<rustls::ClientConfig>>,
    opts: WsOptions,
    jar: Mutex<CookieJar>,
    connection_id: Mutex<Option<String>>,
}

impl std::fmt::Debug for WsLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsLink").field("url", &self.target.url).field("pinned", &self.target.pin.is_some()).finish()
    }
}

impl WsLink {
    pub fn new(target: WsTarget, auth: Option<Arc<dyn WsAuth>>) -> Result<Self, LinkError> {
        let tls = if target.secure { Some(Arc::new(client_tls(target.pin)?)) } else { None };
        Ok(Self { target, auth, resolver: Resolver::system(), tls, opts: WsOptions::default(), jar: Mutex::default(), connection_id: Mutex::default() })
    }

    /// 常用写法：解析地址 + 凭证放 `Authorization: Bearer`（电脑端适配器的默认约定；`token` 为空就不带凭证）。
    /// 头名、前缀要换时用 [`TokenHeader::new`] + [`Self::new`]。
    pub fn from_url(url: &str, pin: Option<&str>, token: Option<Zeroizing<String>>, policy: WsPolicy) -> Result<Self, LinkError> {
        let target = WsTarget::parse(url, pin, policy)?;
        let auth = token.map(|t| Arc::new(TokenHeader::bearer(t)) as Arc<dyn WsAuth>);
        Self::new(target, auth)
    }

    /// 换 DNS 解析（测试里用假的；也可以挂地址过滤）。
    pub fn with_resolver(mut self, resolver: Resolver) -> Self {
        self.resolver = resolver;
        self
    }

    pub fn with_options(mut self, opts: WsOptions) -> Self {
        self.opts = opts;
        self
    }

    pub fn target(&self) -> &WsTarget {
        &self.target
    }

    /// 最近一次握手时对方给的 `Acp-Connection-Id`（只给日志看）。
    pub fn connection_id(&self) -> Option<String> {
        lock(&self.connection_id).clone()
    }

    async fn open(&self) -> Result<AcpStream, TransportError> {
        let tcp = self.tcp().await?;
        match &self.tls {
            None => self.upgrade(tcp).await,
            Some(cfg) => {
                let name = match self.target.ip {
                    Some(ip) => ServerName::IpAddress(ip.into()),
                    None => ServerName::try_from(self.target.host.clone()).map_err(|_| TransportError::Connect(format!("主机名不合法：{}", self.target.host)))?,
                };
                let tls = tokio_rustls::TlsConnector::from(cfg.clone()).connect(name, tcp).await.map_err(|e| tls_error(&e))?;
                self.upgrade(tls).await
            }
        }
    }

    async fn tcp(&self) -> Result<TcpStream, TransportError> {
        let t = &self.target;
        let addrs: Vec<SocketAddr> = match t.ip {
            Some(ip) => vec![SocketAddr::new(ip, t.port)],
            None => self
                .resolver
                .resolve(&t.host)
                .await
                .map_err(|e| TransportError::Connect(format!("解析 {}：{}", t.host, safe_error_text(&e.to_string()))))?
                .into_iter()
                .map(|ip| SocketAddr::new(ip, t.port))
                .collect(),
        };
        let mut last = None;
        for a in addrs {
            match TcpStream::connect(a).await {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return Ok(s);
                }
                Err(e) => last = Some(e),
            }
        }
        Err(TransportError::Connect(format!("连不上 {}：{}", t.host_header(), last.map(|e| e.to_string()).unwrap_or_else(|| "没有可用地址".into()))))
    }

    fn request(&self, key: &str) -> Result<Request<Empty<Bytes>>, TransportError> {
        let mut b = Request::get(self.target.path())
            .header(HOST, self.target.host_header())
            .header(UPGRADE, "websocket")
            .header(CONNECTION, "Upgrade")
            .header("sec-websocket-key", key)
            .header("sec-websocket-version", "13");
        if let Some(ua) = &self.opts.user_agent {
            b = b.header(USER_AGENT, ua.as_str());
        }
        let mut cookies: Vec<String> = Vec::new();
        if let Some(auth) = &self.auth {
            for (name, value) in auth.headers().map_err(|e| TransportError::Connect(format!("鉴权钩子：{e}")))? {
                if name == COOKIE {
                    cookies.push(value.to_str().map_err(|_| TransportError::Connect("鉴权钩子给的 Cookie 不是 ASCII".into()))?.to_string());
                    continue;
                }
                if !header_allowed(&name) {
                    return Err(TransportError::Connect(format!("鉴权钩子给了握手自己要设的请求头：{name}")));
                }
                b = b.header(name, value);
            }
        }
        cookies.extend(lock(&self.jar).header_text());
        if !cookies.is_empty() {
            let mut v = HeaderValue::from_str(&cookies.join("; ")).map_err(|_| TransportError::Connect("Cookie 里有不能放进请求头的字符".into()))?;
            v.set_sensitive(true);
            b = b.header(COOKIE, v);
        }
        b.body(Empty::new()).map_err(|e| TransportError::Connect(format!("组握手请求：{e}")))
    }

    /// HTTP/1.1 升级（hyper），成功后交给 tokio-websockets 分帧。
    async fn upgrade<S>(&self, io: S) -> Result<AcpStream, TransportError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let key = ws_key()?;
        let req = self.request(&key)?;
        let (mut sender, conn) = hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(io))
            .await
            .map_err(|e| TransportError::Connect(format!("握手：{}", error_chain(&e))))?;
        tokio::spawn(async move {
            if let Err(e) = conn.with_upgrades().await {
                log::debug!("acp ws: 握手连接结束：{e}");
            }
        });
        let resp = sender.send_request(req).await.map_err(|e| TransportError::Connect(format!("发握手请求：{}", error_chain(&e))))?;
        let status = resp.status();
        if status != StatusCode::SWITCHING_PROTOCOLS {
            let body = Limited::new(resp.into_body(), MAX_ERROR_BODY).collect().await.map(|c| c.to_bytes()).unwrap_or_default();
            return Err(TransportError::Http { status: status.as_u16(), code: error_code(&body) });
        }
        check_switch(resp.headers(), &key)?;
        lock(&self.jar).absorb(resp.headers(), self.target.secure);
        *lock(&self.connection_id) = resp.headers().get(CONNECTION_ID_HEADER).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(128).collect());
        let upgraded = hyper::upgrade::on(resp).await.map_err(|e| TransportError::Connect(format!("升级：{}", error_chain(&e))))?;
        let ws = ClientBuilder::new().limits(Limits::default().max_payload_len(Some(self.opts.max_message))).take_over(TokioIo::new(upgraded));
        Ok(spawn_pump(ws, &self.opts))
    }
}

impl AcpLink for WsLink {
    fn kind(&self) -> &'static str {
        if self.target.secure { "tunnel-wss" } else { "lan-ws" }
    }

    fn connect<'a>(&'a self, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<AcpStream, TransportError>> {
        Box::pin(async move {
            let limit = self.opts.connect_timeout;
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(TransportError::Connect("已取消".into())),
                r = tokio::time::timeout(limit, self.open()) => match r {
                    Ok(r) => r,
                    Err(_) => Err(TransportError::Connect(format!("{} 秒内没连上 {}", limit.as_secs_f32(), self.target.url))),
                },
            }
        })
    }
}

/// 16 字节随机数的 base64（Sec-WebSocket-Key）。
fn ws_key() -> Result<String, TransportError> {
    let mut k = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut k).map_err(|_| TransportError::Connect("取随机数失败".into()))?;
    Ok(STANDARD.encode(k))
}

fn expected_accept(key: &str) -> String {
    let d = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}{WS_GUID}").as_bytes());
    STANDARD.encode(d.as_ref())
}

/// 101 应答要对：Upgrade / Connection / Accept；我们没提扩展和子协议，对方也不能用。
fn check_switch(h: &HeaderMap, key: &str) -> Result<(), TransportError> {
    let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).unwrap_or("");
    let bad = |why: &str| Err(TransportError::Connect(format!("握手应答不对：{why}")));
    if !get("upgrade").eq_ignore_ascii_case("websocket") {
        return bad("Upgrade 不是 websocket");
    }
    if !get("connection").split(',').any(|t| t.trim().eq_ignore_ascii_case("upgrade")) {
        return bad("Connection 里没有 Upgrade");
    }
    if get("sec-websocket-accept") != expected_accept(key) {
        return bad("Sec-WebSocket-Accept 对不上");
    }
    if h.contains_key("sec-websocket-extensions") || h.contains_key("sec-websocket-protocol") {
        return bad("对方用了我们没提的扩展或子协议");
    }
    Ok(())
}

/// 非 101 应答体里的 `code`（电脑端的错误 JSON：`{ok:false, code:"PAIRING_REQUIRED"}`）。只留 `[A-Z0-9_]`，最多 64 字。
fn error_code(body: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let c = v.get("code")?.as_str()?;
    (!c.is_empty() && c.len() <= 64 && c.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')).then(|| c.to_string())
}

/// TLS 握手失败：钉不符单独说清楚，其余照 rustls 的原因。
fn tls_error(e: &std::io::Error) -> TransportError {
    match e.get_ref().and_then(|x| x.downcast_ref::<rustls::Error>()) {
        Some(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)) => {
            TransportError::Tls("证书和钉住的不一致：可能连到了别的机器，或者电脑换了证书。确认是自己的电脑后请重新钉".into())
        }
        Some(r) => TransportError::Tls(format!("握手失败：{r}")),
        None => TransportError::Connect(format!("TLS 握手时断开：{}", safe_error_text(&e.to_string()))),
    }
}

// —— 收发泵 ——

fn spawn_pump<S>(ws: WebSocketStream<S>, opts: &WsOptions) -> AcpStream
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (out_tx, out_rx) = mpsc::channel::<String>(CHANNEL);
    let (in_tx, in_rx) = mpsc::channel::<String>(CHANNEL);
    let status = StreamStatus::default();
    tokio::spawn(pump(ws, out_rx, in_tx, status.clone(), opts.ping_interval, opts.ping_timeout));
    AcpStream { tx: out_tx, rx: in_rx, status }
}

async fn ws_next<S: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<S>) -> Option<Result<Message, tokio_websockets::Error>> {
    poll_fn(|cx| Pin::new(&mut *ws).poll_next(cx)).await
}

async fn ws_send<S: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<S>, m: Message) -> Result<(), tokio_websockets::Error> {
    poll_fn(|cx| Pin::new(&mut *ws).poll_ready(cx)).await?;
    Pin::new(&mut *ws).start_send(m)?;
    poll_fn(|cx| Pin::new(&mut *ws).poll_flush(cx)).await
}

async fn ws_flush<S: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<S>) -> Result<(), tokio_websockets::Error> {
    poll_fn(|cx| Pin::new(&mut *ws).poll_flush(cx)).await
}

async fn ws_close<S: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<S>) -> Result<(), tokio_websockets::Error> {
    poll_fn(|cx| Pin::new(&mut *ws).poll_close(cx)).await
}

fn io_error(what: &str, e: &tokio_websockets::Error) -> TransportError {
    TransportError::Io(format!("{what}：{}", safe_error_text(&e.to_string())))
}

/// 一条连接一个任务：读帧、写帧、心跳都在这里，库的自动 Pong 也靠这里冲刷出去。
async fn pump<S>(mut ws: WebSocketStream<S>, mut out: mpsc::Receiver<String>, inbound: mpsc::Sender<String>, status: StreamStatus, ping_every: Duration, dead_after: Duration)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + ping_every, ping_every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_rx = Instant::now();
    // 对端发了关闭帧：之后只等库把关闭应答发出去、流自己结束
    let mut peer_closed = false;
    loop {
        tokio::select! {
            m = ws_next(&mut ws) => match m {
                None => {
                    if !peer_closed {
                        status.set(TransportError::Io("连接被对端断开（没有收到关闭帧）".into()));
                    }
                    break;
                }
                Some(Err(e)) => {
                    if !peer_closed {
                        status.set(match &e {
                            tokio_websockets::Error::PayloadTooLong { len, .. } => TransportError::FrameTooLarge(*len),
                            _ => io_error("收消息", &e),
                        });
                    }
                    break;
                }
                Some(Ok(msg)) => {
                    last_rx = Instant::now();
                    if let Some(text) = msg.as_text() {
                        if inbound.send(text.to_owned()).await.is_err() {
                            // 客户端那头已经没了：礼貌关掉
                            let _ = tokio::time::timeout(CLOSE_GRACE, ws_close(&mut ws)).await;
                            break;
                        }
                    } else if msg.is_ping() {
                        // 库已经排好了 Pong，冲刷出去
                        if let Err(e) = ws_flush(&mut ws).await {
                            status.set(io_error("回 Pong", &e));
                            break;
                        }
                    } else if let Some((code, reason)) = msg.as_close() {
                        peer_closed = true;
                        if code != CloseCode::NORMAL_CLOSURE && code != CloseCode::NO_STATUS_RECEIVED {
                            let reason: String = safe_error_text(reason).chars().take(120).collect();
                            let sep = if reason.is_empty() { "" } else { "：" };
                            status.set(TransportError::Io(format!("对端关闭了连接（{}{sep}{reason}）", u16::from(code))));
                        }
                    }
                    // 二进制帧按 RFD 丢掉；Pong 只用来刷新 last_rx
                }
            },
            f = out.recv(), if !peer_closed => match f {
                Some(frame) => {
                    if let Err(e) = ws_send(&mut ws, Message::text(frame)).await {
                        status.set(io_error("发消息", &e));
                        break;
                    }
                }
                None => {
                    // 客户端关了：发关闭帧（1000），等对端回
                    let _ = tokio::time::timeout(CLOSE_GRACE, ws_close(&mut ws)).await;
                    break;
                }
            },
            _ = tick.tick(), if !peer_closed => {
                if last_rx.elapsed() >= dead_after {
                    status.set(TransportError::Io(format!("心跳超时：{} 秒没收到对端任何消息", dead_after.as_secs())));
                    break;
                }
                if let Err(e) = ws_send(&mut ws, Message::ping("")).await {
                    status.set(io_error("发 Ping", &e));
                    break;
                }
            }
        }
    }
    // 丢掉 ws（关 TCP）和 inbound（客户端读到 None，原因看 status）
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pol(allow_loopback: bool, require_pin: bool) -> WsPolicy {
        WsPolicy { allow_loopback, require_pin }
    }

    fn code(r: Result<WsTarget, LinkError>) -> (&'static str, &'static str) {
        match r {
            Err(LinkError::Invalid { code, field, .. }) => (code, field),
            other => panic!("应该报 Invalid：{other:?}"),
        }
    }

    const PIN: &str = "q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA=";

    #[test]
    fn parses_lan_and_tunnel_addresses() {
        let t = WsTarget::parse(" ws://192.168.1.20:8898 ", None, pol(false, false)).unwrap();
        assert_eq!((t.url(), t.plaintext(), t.host_header()), ("ws://192.168.1.20:8898/api/acp/ws", true, "192.168.1.20:8898".to_string()), "路径省略时用电脑端适配器的端点");
        let t = WsTarget::parse("ws://[fd00::5]:9000/acp", None, pol(false, false)).unwrap();
        assert_eq!((t.url(), t.host(), t.host_header()), ("ws://[fd00::5]:9000/acp", "fd00::5", "[fd00::5]:9000".to_string()));
        let t = WsTarget::parse("WSS://Soul.Example.com/x/acp", Some(&format!("sha256/{PIN}")), pol(false, true)).unwrap();
        assert_eq!((t.url(), t.is_secure(), t.host_header()), ("wss://soul.example.com:443/x/acp", true, "soul.example.com".to_string()));
        assert_eq!(t.pin().map(format_pin).as_deref(), Some(PIN));
        // 钉可选（默认），没带 = 走 webpki-roots
        assert!(WsTarget::parse("wss://soul.example.com", None, pol(false, false)).unwrap().pin().is_none());
        // 回环只在 allow_loopback 时放行
        assert!(WsTarget::parse("ws://127.0.0.1:1/acp", None, pol(true, false)).is_ok());
    }

    #[test]
    fn rejects_bad_addresses_with_codes() {
        let p = pol(false, false);
        assert_eq!(code(WsTarget::parse("http://192.168.1.2:1/acp", None, p)), ("LINK_URL_INVALID", "url"));
        assert_eq!(code(WsTarget::parse("192.168.1.2:1", None, p)), ("LINK_URL_INVALID", "url"));
        assert_eq!(code(WsTarget::parse("ws://u:p@192.168.1.2:1/acp", None, p)), ("LINK_URL_INVALID", "url"));
        assert_eq!(code(WsTarget::parse("ws://192.168.1.2:1/acp?token=x", None, p)), ("LINK_URL_INVALID", "url"));
        assert_eq!(code(WsTarget::parse("ws://192.168.1.2:1/acp#x", None, p)), ("LINK_URL_INVALID", "url"));
        assert_eq!(code(WsTarget::parse("ws://192.168.1.2:0/acp", None, p)), ("LINK_URL_INVALID", "url"));
        assert_eq!(code(WsTarget::parse("ws://8.8.8.8:1/acp", None, p)), ("LINK_ADDRESS_NOT_LAN", "url"));
        assert_eq!(code(WsTarget::parse("ws://127.0.0.1:1/acp", None, p)), ("LINK_ADDRESS_NOT_LAN", "url"));
        assert_eq!(code(WsTarget::parse("ws://pc.local:1/acp", None, p)), ("LINK_ADDRESS_NOT_LAN", "url"));
        assert_eq!(code(WsTarget::parse("ws://192.168.1.2:1/acp", Some(PIN), p)), ("LINK_PIN_INVALID", "pin"));
        assert_eq!(code(WsTarget::parse("wss://soul.example.com", Some("abc"), p)), ("LINK_PIN_INVALID", "pin"));
        assert_eq!(code(WsTarget::parse("wss://soul.example.com", Some("YWJj"), p)), ("LINK_PIN_INVALID", "pin"), "base64 但不是 32 字节");
        assert_eq!(code(WsTarget::parse("wss://soul.example.com", None, pol(false, true))), ("LINK_PIN_REQUIRED", "pin"));
        assert_eq!(code(WsTarget::parse("wss://soul.example.com", Some("  "), pol(false, true))), ("LINK_PIN_REQUIRED", "pin"), "空白当没给");
    }

    #[test]
    fn token_header_is_configurable_and_hidden() {
        let t = TokenHeader::new("X-Soul-Key", "Key ", Zeroizing::new("test-token-EXAMPLE".into())).unwrap();
        let h = t.headers().unwrap();
        assert_eq!(h[0].0.as_str(), "x-soul-key");
        assert_eq!(h[0].1.to_str().unwrap(), "Key test-token-EXAMPLE");
        assert!(h[0].1.is_sensitive());
        assert!(!format!("{t:?}").contains("EXAMPLE"), "调试输出不带凭证");
        assert_eq!(TokenHeader::chat_token(Zeroizing::new("fake".into())).headers().unwrap()[0].0.as_str(), "x-chat-token");
        assert_eq!(TokenHeader::bearer(Zeroizing::new("fake".into())).headers().unwrap()[0].1.to_str().unwrap(), "Bearer fake");
        for bad in ["Host", "origin", "Connection", "Upgrade", "Content-Length", "Sec-WebSocket-Key", "坏 头"] {
            assert!(TokenHeader::new(bad, "", Zeroizing::new("fake".into())).is_err(), "{bad}");
        }
        assert!(TokenHeader::chat_token(Zeroizing::new("带\n换行".into())).headers().is_err());
    }

    #[test]
    fn cookie_jar_keeps_replaces_and_deletes() {
        let mut jar = CookieJar::default();
        let mut h = HeaderMap::new();
        h.append(SET_COOKIE, HeaderValue::from_static("affinity=b1; Path=/; HttpOnly"));
        h.append(SET_COOKIE, HeaderValue::from_static("sec=1; Secure"));
        h.append(SET_COOKIE, HeaderValue::from_static("bad name=1"));
        h.append(SET_COOKIE, HeaderValue::from_static("noequals"));
        jar.absorb(&h, false);
        assert_eq!(jar.header_text().as_deref(), Some("affinity=b1"), "明文连接不收 Secure cookie");
        jar.absorb(&h, true);
        assert_eq!(jar.header_text().as_deref(), Some("affinity=b1; sec=1"));
        let mut h = HeaderMap::new();
        h.append(SET_COOKIE, HeaderValue::from_static("affinity=b2"));
        h.append(SET_COOKIE, HeaderValue::from_static("sec=; Max-Age=0"));
        jar.absorb(&h, true);
        assert_eq!(jar.header_text().as_deref(), Some("affinity=b2"));
    }

    #[test]
    fn handshake_helpers() {
        // RFC 6455 §1.3 的例子
        assert_eq!(expected_accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(ws_key().unwrap().len(), 24);
        assert_ne!(ws_key().unwrap(), ws_key().unwrap());
        assert_eq!(error_code(br#"{"ok":false,"code":"PAIRING_REQUIRED"}"#).as_deref(), Some("PAIRING_REQUIRED"));
        assert_eq!(error_code(br#"{"code":"sk-not-a-code"}"#), None, "只收大写、数字、下划线");
        assert_eq!(error_code(b"<html>"), None);
        let mut h = HeaderMap::new();
        h.insert(UPGRADE, HeaderValue::from_static("WebSocket"));
        h.insert(CONNECTION, HeaderValue::from_static("keep-alive, Upgrade"));
        h.insert("sec-websocket-accept", HeaderValue::from_static("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));
        assert!(check_switch(&h, "dGhlIHNhbXBsZSBub25jZQ==").is_ok());
        assert!(check_switch(&h, "AAAAAAAAAAAAAAAAAAAAAA==").is_err());
        h.insert("sec-websocket-extensions", HeaderValue::from_static("permessage-deflate"));
        assert!(check_switch(&h, "dGhlIHNhbXBsZSBub25jZQ==").is_err());
    }
}
